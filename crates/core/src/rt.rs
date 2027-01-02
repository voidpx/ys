use std::{
    cell::{Cell, UnsafeCell}, collections::{HashMap, HashSet, hash_map::Iter}, fmt::{Display, Error}, marker::PhantomData, str::Chars, sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use ys_macros::ys_type;

use crate::{
    argument_error, endofiter_error,
    error::YsError,
    gc,
    heap::Node,
    index_out_of_bounds_error,
    module::{Function, Module},
    runtime_error, stack_underflow_error, type_error,
    utility::{do_after, do_on_err},
    vm::{YsVM, cur_vm, cur_yr},
    vm_error,
    yr::YsRoutine,
};

#[derive(Debug)]
pub enum CallResult {
    Return(Option<Value>),
    Restart, // restart the call when it's ready next time
    Yield,   // continue with next instructions when it's ready next time
    Continue,
}

pub type YsResult<T> = Result<T, YsError>;

/// ======= stack allocation======
pub const VT_NULL: u8 = 0;
pub const VT_INTEGER: u8 = 1;
pub const VT_FLOAT: u8 = 2;
pub const VT_BOOL: u8 = 3;
pub const VT_CHAR: u8 = 4;
pub const VT_STR: u8 = 5; // pointer to &str
pub const VT_FUNC: u8 = 6;

pub const VT_NMCALL: u8 = 7;
pub const VT_YMCALL: u8 = 8;
pub const VT_CMCALL: u8 = 9;

pub const VT_MODULE: u8 = 10;
pub const VT_YR: u8 = 11;

// staticly allocated
pub const VT_TYPE: u8 = 12;

/// ======== heap allocation=======
pub const VT_HEAP_OBJ: u8 = 13;
pub const VT_STRING: u8 = VT_HEAP_OBJ; // short strings (len <= 8) are not heap allocated
pub const VT_OBJECT: u8 = VT_HEAP_OBJ + 1;
pub const VT_ARRAY: u8 = VT_HEAP_OBJ + 2;
pub const VT_BYTEARRAY: u8 = VT_HEAP_OBJ + 3;
pub const VT_SLICE: u8 = VT_HEAP_OBJ + 4;
pub const VT_CLOSURE: u8 = VT_HEAP_OBJ + 5;
pub const VT_UPVALUE: u8 = VT_HEAP_OBJ + 6;
pub const VT_RANGE: u8 = VT_HEAP_OBJ + 7;
pub const VT_ITERATOR: u8 = VT_HEAP_OBJ + 8;
pub const VT_ERROR: u8 = VT_HEAP_OBJ + 9;
pub const VT_OPAQUE: u8 = VT_HEAP_OBJ + 10;
pub const VT_MAX: u8 = VT_OPAQUE;

// 6 bits type
// pub const TYPE_MASK: u64 = 0xff00000000000000;
pub const TYPE_SHIFT: u64 = 56;
pub const AUX_TYPE_SHIFT: u64 = 48;

pub const TYPE_ATTR_MASK: u8 = 0xe0;
pub const TYPE_ATTR_SHIFT: u8 = 5;

#[derive(PartialEq, Eq, Copy, Clone, Hash)]
pub struct Value {
    pub info: u64,
    pub obj: u64,
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Value")
            .field("type", &self.get_obj_type().map_err(|_| Error {})?.name())
            .field("obj", &format_args!("{:#x}", self.obj))
            .finish()
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.format().map_err(|_| Error {})?)
    }
}

impl Value {
    #[inline]
    pub fn null() -> Self {
        Self {
            info: (VT_NULL as u64) << TYPE_SHIFT,
            obj: 0,
        }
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

    pub fn char(v: char) -> Self {
        Self {
            info: (VT_CHAR as u64) << TYPE_SHIFT,
            obj: v as u64,
        }
    }

    #[inline]
    pub fn str(v: &'static &str) -> Self {
        Self {
            info: (VT_STR as u64) << TYPE_SHIFT,
            obj: v as *const &str as u64,
        }
    }

    fn get_short_str(&self) -> Option<&str> {
        if self.get_type() != VT_STRING {
            return None;
        }
        let ta = self.get_type_attr();
        if let Some(len) = ta {
            // short string stored in place
            assert!(len <= 8);
            let p = &self.obj as *const u64 as *const u8;
            let s = unsafe {
                let b = std::slice::from_raw_parts(p, len as usize);
                std::str::from_utf8_unchecked(b)
            };
            return Some(s);
        }
        None
    }

    #[inline]
    pub fn get_str(&self) -> YsResult<&str> {
        let s = match self.get_type() {
            VT_STR => unsafe { *(self.obj as *const &str) },
            VT_STRING => {
                let ss = self.get_short_str();
                if let Some(s) = ss {
                    s
                } else {
                    let m = self.get_heap_obj::<String>()?;
                    m.get_object().as_str()
                }
            }
            _ => {
                return Err(type_error!("{:?} is not a String or StringRef", self));
            }
        };
        Ok(s)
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
            obj: id,
        }
    }

    #[inline]
    pub fn ys_type(t: &'static YsObjectType<()>) -> Self {
        Self {
            info: (VT_TYPE as u64) << TYPE_SHIFT,
            obj: t as *const YsObjectType<()> as u64,
        }
    }

    #[inline]
    pub fn get_yr(&self) -> YsResult<Arc<YsRoutine>> {
        self.check_type(VT_YR, "YsRoutine")?;
        let r = cur_vm()
            .ys_routines
            .do_read(|m| m.get(&self.obj).cloned())
            .ok_or_else(|| vm_error!("Referencing a non-existent yr"))?;
        Ok(r)
    }

    #[inline]
    pub fn module(id: u32) -> Self {
        Self {
            info: (VT_MODULE as u64) << TYPE_SHIFT,
            obj: id as u64,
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
                let this_info = Self::with_type(Self::retain_attr(self.info), self.get_aux_type());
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
                        info: this_info,
                        obj: self.obj,
                    },
                    method: meth,
                })
            }
            _ => return Err(type_error!("Value {} is not a Callable", self)),
        };
        Ok(c)
    }

    pub fn callable(v: Callable) -> YsResult<Self> {
        match v {
            Callable::Func(f) => Ok(Self::func(f)),
            Callable::Closure(c) => Ok(c),
            Callable::ObjectMeth(m) => {
                let this = m.this;
                let mut vt = Self::with_aux_type(Self::retain_attr(this.info), this.get_type());
                match m.method {
                    MethodCallable::Func(f) => {
                        vt |= Self::with_type(vt, VT_YMCALL);
                        vt |= ((f.module_idx as u64) & 0xffff) << 32 | f.func_idx as u64;
                    }
                    MethodCallable::Closure(c) => {
                        vt |= Self::with_type(vt, VT_CMCALL);
                        vt |= c.obj;
                    }
                    MethodCallable::Method(m) => {
                        vt |= Self::with_type(vt, VT_NMCALL);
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
        let len = v.len();
        if len <= size_of::<u64>() {
            let info = Self::encode_info_with_attr(VT_STRING, len as u8);
            let r = Self { info, obj: 0 };
            let dst = &r.obj as *const u64 as *mut u8;
            unsafe { std::ptr::copy_nonoverlapping(v.as_bytes().as_ptr(), dst, len) };
            return r;
        }
        Self::new_heap_obj(v, *STRINGTYPE)
    }

    #[inline]
    pub fn byte_array(v: Vec<u8>) -> Self {
        Self::new_heap_obj(v, *BYTEARRAYTYPE)
    }

    #[inline]
    pub fn array(v: Vec<Value>) -> Self {
        Self::new_heap_obj(v, *ARRAYTYPE)
    }

    #[inline]
    pub fn slice(v: Slice) -> Self {
        Self::new_heap_obj(v, *SLICETYPE)
    }

    #[inline]
    pub fn object(v: HashMap<String, Value>) -> Self {
        Self::new_heap_obj(v, *OBJECTTYPE)
    }

    #[inline]
    pub fn closure(v: Closure) -> Self {
        Self::new_heap_obj(v, *CLOSURETYPE)
    }

    #[inline]
    pub fn upvalue(v: UpValue) -> Self {
        Self::new_heap_obj(v, *UPVALUETYPE)
    }

    #[inline]
    pub fn range(v: Range) -> Self {
        Self::new_heap_obj(v, *RANGETYPE)
    }

    #[inline]
    pub fn iterator(v: Iterator) -> Self {
        Self::new_heap_obj(v, *ITERATORTYPE)
    }

    pub fn error(v: YsError) -> Self {
        Self::new_heap_obj(v, *YSERRORTYPE)
    }

    pub fn new_heap_obj<T>(v: T, tp: &'static YsObjectType<T>) -> Self {
        assert!(tp.vt >= VT_HEAP_OBJ);
        let r = Self::heap_alloc(tp.vt, || cur_vm().heap.alloc(v, tp));
        r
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
        self.is(VT_NULL)
    }

    #[inline]
    pub fn is(&self, tp: u8) -> bool {
        self.get_type() == tp
    }

    #[inline]
    pub fn is_str_compitible(&self) -> bool {
        self.is(VT_STR) || self.is(VT_STRING)
    }

    #[inline]
    pub fn get_ys_type(&self) -> YsResult<&'static YsObjectType<()>> {
        self.check_type(VT_TYPE, "Type")?;
        let t = unsafe { &*(self.obj as *const YsObjectType<()>) };
        Ok(t)
    }

    #[inline]
    pub fn get_type(&self) -> u8 {
        self.get_type_byte() & !TYPE_ATTR_MASK
    }

    fn get_aux_type(&self) -> u8 {
        self.get_aux_type_byte() & !TYPE_ATTR_MASK
    }

    #[inline]
    fn get_type_byte(&self) -> u8 {
        (self.info >> TYPE_SHIFT) as u8
    }

    fn get_aux_type_byte(&self) -> u8 {
        (self.info >> AUX_TYPE_SHIFT) as u8
    }

    fn retain_attr(info: u64) -> u64 {
        ((info >> AUX_TYPE_SHIFT) & 0xe0e0) << AUX_TYPE_SHIFT
    }

    fn encode_info_with_attr(tp: u8, attr: u8) -> u64 {
        assert!(tp <= VT_MAX && attr < 32); // only 5 bits
        let t = (((0b100u8 | (attr >> 3)) << TYPE_ATTR_SHIFT) | tp) as u16;
        let ta = (t << 8) | ((attr & 0b111) << TYPE_ATTR_SHIFT) as u16;
        (ta as u64) << AUX_TYPE_SHIFT
    }

    fn with_type(info: u64, tp: u8) -> u64 {
        assert!(tp <= VT_MAX);
        info | (tp as u64) << TYPE_SHIFT
    }

    fn with_aux_type(info: u64, atp: u8) -> u64 {
        assert!(atp <= VT_MAX);
        info | (atp as u64) << AUX_TYPE_SHIFT
    }

    #[inline]
    pub fn get_type_attr(&self) -> Option<u8> {
        let mut a = self.get_type_byte() >> TYPE_ATTR_SHIFT;
        if a & 0b100 == 0 {
            // no attribute
            return None;
        }
        a = (a & 0b11) << 3;
        let ax = self.get_aux_type_byte() >> TYPE_ATTR_SHIFT;
        Some(a | ax)
    }

    #[inline]
    pub fn get_obj_type(&self) -> YsResult<&'static YsObjectType<()>> {
        let t = match self.get_type() {
            VT_OPAQUE => self.get_heap_obj()?.get_type(),
            tp @ _ => YS_TYPES[tp as usize],
        };
        Ok(t)
    }

    #[inline]
    pub fn instance_of<T>(&self, t: &'static YsObjectType<T>) -> YsResult<bool> {
        Ok(self.get_obj_type()?.is_same_as(t))
    }

    #[inline]
    pub fn get_type_name(&self) -> YsResult<&str> {
        Ok(self.get_obj_type()?.name())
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
        let t = self.get_type();
        if t < VT_HEAP_OBJ {
            return false;
        }
        if t == VT_STRING && self.get_type_attr().is_some() {
            return false;
        }
        true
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
    pub fn get_char(&self) -> YsResult<char> {
        self.check_type(VT_CHAR, "Char")?;
        Ok(char::from_u32(self.obj as u32).ok_or(argument_error!("Invalid char: {}", self.obj))?)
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
    pub fn get_string_mut(&mut self) -> YsResult<&'static mut String> {
        self.check_type(VT_STRING, "String")?;
        let ss = self.get_short_str();
        if let Some(s) = ss {
            // move it to the heap where it's mutable
            let hs = s.to_string();
            *self = Value::new_heap_obj(hs, *STRINGTYPE);
        }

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
    pub fn get_slice(&self) -> YsResult<&'static mut Slice> {
        self.check_type(VT_SLICE, "Slice")?;
        let m = self.get_heap_obj::<Slice>()?;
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
    pub fn get_range(&self) -> YsResult<&'static mut Range> {
        self.check_type(VT_RANGE, "Range")?;
        let m = self.get_heap_obj::<Range>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_iterator(&self) -> YsResult<&'static mut Iterator> {
        self.check_type(VT_ITERATOR, "Iterator")?;
        let m = self.get_heap_obj::<Iterator>()?;
        Ok(m.get_object())
    }

    #[inline]
    pub fn get_error(&self) -> YsResult<&'static mut YsError> {
        self.check_type(VT_ERROR, "Error")?;
        let m = self.get_heap_obj::<YsError>()?;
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

    /// A non-heap type that still owns a heap `this`/closure (bound method).
    #[inline]
    fn is_method_call(&self) -> bool {
        matches!(self.get_type(), VT_YMCALL | VT_CMCALL | VT_NMCALL)
    }

    pub fn get(&self) -> Value {
        if self.is_heap_obj() {
            let o: &mut YsObject<()> = self.get_heap_obj().unwrap();
            // if self.is(VT_ARRAY) {
            //     println!("{:x} ARRAY GET", o as *const YsObject<()> as usize);
            // }
            o.get();
        } else if self.is(VT_YR) {
            // special for yr
            cur_vm().ys_routines.do_read(|m| {
                // we must hold the ref, otherwise would be bug
                m.get(&self.obj).unwrap().get();
            });
        } else if self.is_method_call() {
            // Bound-method objects own `this` (and possibly a closure) even
            // though their type tag is not a heap type.
            if let Ok(Callable::ObjectMeth(m)) = self.get_callable() {
                m.this.get();
                if let MethodCallable::Closure(c) = m.method {
                    c.get();
                }
            }
        }
        *self
    }

    pub fn get_ref_count(&self) -> u64 {
        if self.is_heap_obj() {
            let o: &mut YsObject<()> = self.get_heap_obj().unwrap();
            let r = o.get_ref_count();
            assert!(
                r > 0,
                "BUG: heap object has zero reference count: {:?}",
                self
            );
            r
        } else if self.is(VT_YR) {
            let yr = cur_vm().ys_routines.do_read(|m| m.get(&self.obj).cloned());
            yr.unwrap().get_ref_count()
        } else {
            0
        }
    }

    pub fn put(&self) -> u64 {
        if self.is_heap_obj() {
            let o: &mut YsObject<()> = self.get_heap_obj().unwrap();
            // if self.is(VT_ARRAY) {
            //     println!("{:x} ARRAY PUT", o as *const YsObject<()> as usize);
            // }
            o.put()
        } else if self.is(VT_YR) {
            // special for yr
            let yr = cur_vm().ys_routines.do_read(|m| m.get(&self.obj).cloned());
            // may drop it, do it outside the lock
            yr.unwrap().put()
        } else if self.is_method_call() {
            // Bound-method objects own `this` (and possibly a closure).
            if let Ok(Callable::ObjectMeth(m)) = self.get_callable() {
                m.this.put();
                if let MethodCallable::Closure(c) = m.method {
                    c.put();
                }
            }
            0
        } else {
            0
        }
    }
}

const fn to_raw_type<T>(t: &YsObjectType<T>) -> &YsObjectType<()> {
    let p = t as *const YsObjectType<T> as *const YsObjectType<()>;
    unsafe { &*p }
}

impl Value {
    pub fn format(&self) -> YsResult<String> {
        let mut visited = HashSet::new();
        self.format_recursive(&mut visited)
    }

    fn format_func(f: Func) -> YsResult<String> {
        let m = cur_vm().get_module(f.module_idx as usize)?;
        let fname = m
            .module
            .get_function(f.func_idx as usize)
            .map(|f| f.name.as_str())
            .unwrap_or("");
        Ok(format!("{}.{}", m.module.name.as_str(), fname))
    }

    fn format_recursive(&self, visited: &mut HashSet<Value>) -> YsResult<String> {
        if self.is_heap_obj() && visited.contains(self) {
            return Ok(format!("<Ref Cycle Object({:?})>", *self));
        }
        visited.insert(*self);
        let t = self.get_type();
        let s = match t {
            VT_NULL => "null".to_string(),
            VT_INTEGER => self.get_int()?.to_string(),
            VT_FLOAT => self.get_float()?.to_string(),
            VT_BOOL => self.get_bool()?.to_string(),
            VT_CHAR => format!("'{}'", self.get_char()?),
            VT_STR | VT_STRING => format!("\"{}\"", self.get_str()?.to_string()),
            VT_ARRAY => {
                let mut parts = Vec::new();
                let a = self.get_array()?;
                for v in a {
                    parts.push(v.format_recursive(visited)?);
                }
                format!("[ {} ]", parts.join(", "))
            }
            VT_BYTEARRAY => {
                let mut parts = Vec::new();
                let a = self.get_byte_array()?;
                for b in a {
                    parts.push(format!("{:#x}", b));
                }
                format!("[ {} ]", parts.join(", "))
            }

            VT_SLICE => {
                let s = self.get_slice()?;
                let o = s.to_owned()?;
                do_after(
                    || o.format_recursive(visited),
                    || {
                        o.put();
                    },
                )?
            }

            VT_OBJECT => {
                let map = self.get_object()?;
                let mut parts = Vec::new();
                for (k, v) in map {
                    let v_str = v.format_recursive(visited)?;
                    parts.push(format!("\"{}\": {}", k, v_str));
                }
                parts.sort(); // Deterministic output
                format!("{{ {} }}", parts.join(", "))
            }
            VT_TYPE => {
                let t0 = self.get_obj_type()?;
                let t = self.get_ys_type()?;
                format!("{}({})", t0.name(), t.name())
            }
            VT_FUNC | VT_CLOSURE | VT_NMCALL | VT_YMCALL | VT_CMCALL => {
                let c = self.get_callable()?;
                match c {
                    Callable::Func(f) => {
                        format!("Function({})", Self::format_func(f)?)
                    }
                    Callable::Closure(c) => {
                        let closure = c.get_closure()?;
                        let fstr = Self::format_func(closure.func)?;
                        format!("Closure({}, upvalues: {})", fstr, closure.upvalues.len())
                    }
                    Callable::ObjectMeth(m) => match m.method {
                        MethodCallable::Func(f) => {
                            let fstr = Self::format_func(f)?;
                            format!(
                                "Method(this: {}, {})",
                                m.this.format_recursive(visited)?,
                                fstr
                            )
                        }
                        MethodCallable::Closure(f) => {
                            let closure = f.get_closure()?;
                            let fstr = Self::format_func(closure.func)?;
                            format!(
                                "Method(this: {}, {}, upvalues: {})",
                                m.this,
                                fstr,
                                closure.upvalues.len()
                            )
                        }
                        MethodCallable::Method(f) => {
                            let t = m.this.get_obj_type()?;
                            let meth = t
                                .methods_ref
                                .iter()
                                .find(|(_, i)| **i == f)
                                .map(|(n, _)| *n)
                                .ok_or_else(|| vm_error!("Method not found: {}.{}", t.name, f))?;

                            format!("Method(this: {}, {}.{})", m.this, t.name, meth)
                        }
                    },
                }
            }
            VT_UPVALUE => {
                format!("UpValue")
            }
            VT_YR => {
                format!("YsRoutine({})", self.get_yr()?.id)
            }
            VT_MODULE => {
                format!("Module({})", self.get_module_id()?)
            }
            VT_ERROR => self.get_error()?.to_string(),
            VT_RANGE => {
                let range = self.get_range()?;
                let inclusive_str = if range.inclusive { ", inclusive" } else { "" };
                format!(
                    "Range(first: {}, step: {}, last: {}{})",
                    range.start, range.step, range.end, inclusive_str
                )
            }
            VT_ITERATOR => {
                let iter = self.get_iterator()?;
                format!(
                    "Iterator(source: {:?}, state: {:?})",
                    iter.source, iter.state
                )
            }

            VT_OPAQUE => {
                format!("Opaque({})", self.get_type_name()?)
            }
            _ => {
                format!("Unknown({})", self.get_type_name()?)
            }
        };
        Ok(s)
    }
}

/// A canonical integer range. It yields `first, first+step, ...` for as long as
/// the current value is inside `first..=last` (inclusive of `last`). `step` is
/// +1 (ascending) or -1 (descending). `inclusive` records whether the range was
/// written with `..=` (true) or `..` (false) so values can be displayed
/// faithfully. `RangeValue::EMPTY` has no elements.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    pub start: i64,
    pub end: i64,
    pub step: i64,
    pub inclusive: bool,
}

impl Range {
    pub const EMPTY: Range = Range {
        start: 0,
        end: 0,
        step: 1,
        inclusive: false,
    };

    pub fn new(start: i64, end: i64, inclusive: bool) -> Self {
        if start <= end {
            Range {
                start,
                end,
                step: 1,
                inclusive,
            }
        } else {
            Self::EMPTY
        }
    }

    pub fn rev(&self) -> Self {
        let end = if self.inclusive {
            self.end
        } else {
            self.end - 1
        };
        Self {
            start: end,
            end: self.start,
            step: -1,
            inclusive: true,
        }
    }

    pub fn len(&self) -> usize {
        let l = self.end - self.start;
        l.max(0) as usize
    }
}

#[derive(Debug, Clone)]
pub struct IterState {
    pub state: *const (),
    pub destructor: Option<fn(&IterState)>,
}

impl IterState {
    pub fn get_state<T>(&self) -> &mut T {
        let r = unsafe { &mut *(self.state as *mut T) };
        r
    }
}

#[derive(Debug, Clone)]
pub struct Iterator {
    pub source: Value,
    pub state: IterState,
    pub func: Option<IterFunc>,
}

#[derive(Debug, Clone)]
pub enum IterFunc {
    Map(Value),
    Filter(Value),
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
        *self = UpValue::Closed(value.get());
    }

    pub fn close_on_call_stack(&mut self, stack: &mut CallStack) {
        if let UpValue::Open {
            frame_index,
            slot_index,
        } = self
        {
            let v = &mut stack.frames[*frame_index].local_variables[*slot_index];
            self.close(v.0); // ownership transfered to the up value
            v.1 = Value::null(); // already closed, clear the reference
        }
    }
}

#[derive(Debug, Clone)]
pub enum Callable {
    Func(Func),
    Closure(Value),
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

pub type Destructor<T> = fn(&mut T) -> usize;

/// native method borrows this and args, but moves the return value to the caller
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
    pub vt: u8, // VT_XXX
    pub name: &'static str,
    pub destructor: Option<Destructor<YsObject<T>>>,
    pub methods_ref: HashMap<&'static str, u32>,
    pub methods: Vec<NativeMethod>,
    pub get_attr: Option<fn(Value, Value) -> YsResult<Option<Value>>>,
    pub set_attr: Option<fn(Value, Value, Value) -> YsResult<()>>,
    pub iter: Option<fn(Value) -> YsResult<Value>>,
    pub iter_next: Option<fn(Value) -> YsResult<CallResult>>,
    pub gc_mark: Option<fn(Value) -> YsResult<()>>,
    pub operators: Operators,
    _mark: PhantomData<T>,
}

unsafe impl<T> Sync for YsObjectType<T> {}
unsafe impl<T> Send for YsObjectType<T> {}

static YS_TYPE_TYPE: LazyLock<&'static YsObjectType<()>> = LazyLock::new(|| {
    let t = init_ys_object_root_type();
    t
});

fn get_type_name(this: Value, _: &[Value]) -> YsResult<CallResult> {
    let t = this.get_ys_type()?;
    let name = Value::str(&t.name);
    Ok(CallResult::Return(Some(name)))
}

fn init_ys_object_root_type() -> &'static YsObjectType<()> {
    let t = YsObjectType {
        obj: YsObject {
            node: Node::new(),
            __type: std::ptr::null(),
            rc: AtomicU64::new(0),
            obj: UnsafeCell::new(()),
            gc_marked: false,
        },
        name: "Type",
        vt: 0,
        destructor: None,
        methods: vec![get_type_name],
        methods_ref: HashMap::from([("name", 0)]),
        get_attr: None,
        set_attr: None,
        iter: None,
        iter_next: None,
        gc_mark: None,
        operators: Operators::new(),
        _mark: PhantomData,
    };
    let mp = Box::leak(Box::new(t));
    mp.vt = VT_OPAQUE;
    mp.obj.__type = mp as *const YsObjectType<()>;
    mp.obj.obj = UnsafeCell::new(());
    mp
}

impl<T: Sized + 'static> YsObjectType<T> {
    fn new0(name: &'static str) -> Self {
        Self {
            obj: YsObject::new((), *YS_TYPE_TYPE),
            name: name,
            vt: 0,
            destructor: None,
            methods: Vec::new(),
            methods_ref: HashMap::new(),
            get_attr: None,
            set_attr: None,
            iter: None,
            iter_next: None,
            gc_mark: None,
            operators: Operators::new(),
            _mark: PhantomData,
        }
    }

    pub fn alloc_object(&self, v: T) -> &mut YsObject<T> {
        let p = Box::new(YsObject::new(v, self));
        let r = Box::leak(p);
        assert!(
            self.destructor.is_some(),
            "heap allocated types must have a destructor"
        );
        // println!("allocated({} @ {:#x}), size: {}", self.name(), r as *const YsObject<T> as usize, size_of_val(&*r));
        r
    }

    pub fn free_object(&self, o: &mut YsObject<T>) {
        // heap object must have a destructor that takes care of freeing the memory
        // because only the type instance knows the concrete type to free
        // let tp = o.get_type().name().to_string();
        // let addr = o as *const YsObject<T> as usize;
        let _freed = self.destructor.unwrap()(o);
        // println!("freed ({} @ {:#x}, size: {}", tp, addr, freed);
    }

    pub fn load_method(&self, obj: Value, key: Value) -> YsResult<Option<Value>> {
        let k = key.get_str()?;
        self.load_method_by_name(obj, k)
    }

    pub fn load_method_by_name(&self, obj: Value, key: &str) -> YsResult<Option<Value>> {
        let a = self
            .methods_ref
            .get(key)
            .ok_or_else(|| argument_error!("Attribute not found: {}.{}", self.name, key))?;
        let c = Callable::ObjectMeth(ObjectMethodCall {
            this: obj.get(),
            method: MethodCallable::Method(*a),
        });
        Ok(Some(Value::callable(c)?))
    }

    pub fn load_attr(&self, obj: Value, key: Value) -> YsResult<Option<Value>> {
        let r = if let Some(l) = self.get_attr {
            l(obj, key)?
        } else {
            None
        };
        if r.is_some() {
            Ok(r)
        } else {
            self.load_method(obj, key)
        }
    }

    pub fn obj_to_string(&self, v: Value) -> YsResult<String> {
        if let Some(i) = self.methods_ref.get("toString") {
            let m = self.methods[*i as usize];
            let r = m(v, &[])?;
            match r {
                CallResult::Return(v) => {
                    if let Some(s) = v {
                        let r = s.get_str();
                        if let Ok(r) = r {
                            let st = r.to_string();
                            s.put();
                            return Ok(st);
                        } else {
                            s.put();
                            return Err(r.unwrap_err());
                        }
                    }
                }
                _ => {}
            }
        }
        let s = v.format()?;
        Ok(s)
    }

    fn to_string(v: Value, _args: &[Value]) -> YsResult<CallResult> {
        let s = v.format()?;
        Ok(CallResult::Return(Some(Value::string(s))))
    }

    fn map(v: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        args[0].get_callable()?;
        let a = vec![v.get()];

        let vm = cur_vm();
        let cr = cur_yr().unwrap();
        let s = cr.state();
        let stack = &mut s.stack;
        let cs = &mut s.call_stack;

        // replace the current frame (map())
        vm.pop_frame(cs, stack, false);

        let f = CallFrame::new(&cur_vm(), args[0].get(), a, s.stack.len())?;
        cs.frames.push(f);
        Ok(CallResult::Continue)
    }

    pub fn new(
        name: &'static str,
        methods: HashMap<&'static str, NativeMethod>,
        vt: u8,
    ) -> &'static mut YsObjectType<T> {
        let mut t = Self::new0(name);
        let mut copy = methods.clone();
        if !copy.contains_key("map") {
            copy.insert("map", Self::map);
        }
        if !methods.contains_key("toString") {
            copy.insert("toString", Self::to_string);
        }

        copy.iter().for_each(|(k, v)| {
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

        mp
    }

    pub fn name(&self) -> &str {
        self.name
    }

    pub fn is_same_as<O>(&self, t: &YsObjectType<O>) -> bool {
        std::ptr::addr_eq(self, t)
    }
}

#[derive(Debug)]
#[repr(C)]
pub struct YsObject<T: Sized + 'static> {
    pub node: Node,
    pub __type: *const YsObjectType<T>,
    pub gc_marked: bool,
    pub rc: AtomicU64,
    // ensure proper alignment for any T
    pub obj: UnsafeCell<T>,
}

impl<T: Sized> YsObject<T> {
    fn new(v: T, t: &YsObjectType<T>) -> Self {
        Self {
            node: Node::new(),
            __type: t as *const YsObjectType<T>,
            rc: AtomicU64::new(1), // initial reference count is 1
            obj: UnsafeCell::new(v),
            gc_marked: false,
        }
    }

    pub fn get(&self) -> &Self {
        cur_vm().heap.get(self)
    }

    pub fn put(&mut self) -> u64 {
        cur_vm().heap.put(self)
    }

    pub fn get_ref_count(&self) -> u64 {
        self.rc.load(Relaxed)
    }

    pub fn get_type(&self) -> &'static YsObjectType<T> {
        unsafe { &*self.__type }
    }

    pub fn get_object(&self) -> &mut T {
        unsafe { &mut *self.obj.get() }
    }

    pub fn get_as<R>(&self) -> &mut R {
        unsafe { &mut *(self.obj.get() as *mut R) }
    }

    #[inline]
    pub fn from_raw(o: &mut YsObject<()>) -> &mut YsObject<T> {
        unsafe { &mut *(o as *const YsObject<()> as *mut YsObject<T>) }
    }

    #[inline]
    pub fn to_raw(o: &mut YsObject<T>) -> *const YsObject<()> {
        o as *const YsObject<T> as *const YsObject<()>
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
        // println!("stack push {}", val);
        self.data.push(val);
    }

    pub fn pop(&mut self) -> Result<Value, YsError> {
        let r = self
            .data
            .pop()
            .ok_or_else(|| stack_underflow_error!("Stack underflow"));

        // if let Ok(ret) = r.clone() {
        //     println!("stack pop {}", ret);
        // }
        r
    }

    pub fn peek(&self) -> Result<Value, YsError> {
        self.data
            .last()
            .cloned()
            .ok_or_else(|| vm_error!("Stack is empty"))
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn clear(&mut self) {
        self.data.iter_mut().for_each(|v| {
            v.put();
        });
        self.data.clear();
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
pub struct PendingFinally {
    pub start_ip: u32,
    pub end_ip: u32, // exclusive
    pub resume_ip: u32,
}

#[derive(Debug, Clone)]
pub struct YsCallFrame {
    pub closure: Option<Value>, // VT_CLOSURE
    pub module_idx: usize,
    pub func_index: usize,
    pub module: &'static Module,
    pub func: &'static Function,
    pub ip: usize,
    pub upvalues: Vec<Value>, // borrows from closure
    pub function_name: String,
    pub pending_finally: Vec<PendingFinally>,
}

#[derive(Debug, Clone)]
pub enum Frame {
    NativeMethodFrame(NativeMethodFrame),
    YsCallFrame(YsCallFrame),
}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub callable: Value,
    pub local_variables: Vec<(Value, Value)>,
    pub frame: Frame,
    pub stack_bp: usize,
}

impl CallFrame {
    /// consumes args & callable
    pub fn new(
        vm: &Arc<YsVM>,
        callable: Value,
        args: Vec<Value>,
        stack_bp: usize,
    ) -> YsResult<Self> {
        let mut loc = Vec::with_capacity(args.len());
        for v in &args {
            loc.push((*v, Value::null())); // not referenced by any inner closure initially
        }
        struct FrameInfo {
            closure: Option<Value>,
            func: Func,
            this: Option<Value>,
            upvalues: Vec<Value>,
        }

        let cleanup = || {
            callable.put();
            args.iter().for_each(|a| {
                a.put();
            });
        };

        let call = do_on_err(|| callable.get_callable(), || cleanup())?;

        let f = match call {
            Callable::Func(f) => FrameInfo {
                closure: None,
                func: f,
                this: None,
                upvalues: Vec::new(),
            },
            Callable::Closure(c) => {
                let closure = c.get_closure().unwrap();
                FrameInfo {
                    closure: Some(c.get()),
                    func: closure.func,
                    this: None,
                    upvalues: closure.upvalues.clone(),
                }
            }
            Callable::ObjectMeth(m) => {
                let this = m.this.get(); // own
                match m.method {
                    MethodCallable::Func(f) => FrameInfo {
                        closure: None,
                        func: f,
                        this: Some(this),
                        upvalues: Vec::new(),
                    },
                    MethodCallable::Closure(c) => {
                        let closure = c.get_closure().unwrap();
                        FrameInfo {
                            closure: Some(c.get()),
                            func: closure.func,
                            this: Some(this),
                            upvalues: closure.upvalues.clone(),
                        }
                    }
                    MethodCallable::Method(m) => {
                        let t = this.get_obj_type()?;
                        let meth = *t.methods.get(m as usize).ok_or_else(|| {
                            vm_error!("Method not found, index: {}, type: {}", m, t.name)
                        })?;
                        let fname = *t
                            .methods_ref
                            .iter()
                            .find(|(_, i)| **i == m)
                            .ok_or_else(|| {
                                vm_error!("Method not found, index: {}, type: {}", m, t.name)
                            })
                            .unwrap()
                            .0;
                        let frame = Frame::NativeMethodFrame(NativeMethodFrame {
                            this: this,
                            method: meth,
                            func_name: fname,
                        });
                        return Ok(Self {
                            callable,
                            local_variables: loc,
                            frame,
                            stack_bp,
                        });
                    }
                }
            }
        };
        if let Some(v) = f.this {
            // owns this
            loc.insert(0, (v, Value::null()));
        }

        let mut module = vm.get_module(f.func.module_idx as usize).unwrap();
        let mut func = module
            .module
            .get_function(f.func.func_idx as usize)
            .ok_or_else(|| {
                vm_error!(
                    "Function not found, index: {}, module: {}",
                    f.func.func_idx,
                    &module.module.name
                )
            }).unwrap();

        let mut m_idx = f.func.module_idx as usize;
        let mut f_idx = f.func.func_idx as usize;
        if func.is_native() && module.module.ex_module.is_none() {
            // only builtin functions called without the module prefix go here
            let m = vm.load_module("builtin").unwrap();
            let bm = m.0.module;
            let bf = bm
                .load_function(&func.name)
                .ok_or_else(|| runtime_error!("No builtin function found: {}", &func.name))
                .unwrap();
            if bm.ex_module.is_none() {
                return Err(vm_error!(
                    "No interpreter for native function: {}",
                    &func.name
                ));
            }
            m_idx = m.1;
            f_idx = bf.0;
            module = m.0;
            func = bf.1;
        }

        Ok(CallFrame {
            callable,
            local_variables: loc,
            frame: Frame::YsCallFrame(YsCallFrame {
                closure: f.closure,
                module_idx: m_idx,
                func_index: f_idx,
                module: module.module,
                func: func,
                ip: 0,
                upvalues: f.upvalues,
                function_name: func.name.clone(),
                pending_finally: vec![],
            }),
            stack_bp,
        })
    }

    pub fn drop_local(local: &mut (Value, Value)) {
        let (v, u) = local;
        if !u.is_null() {
            // local (v, u) doens't own the UpValue, it's the closure that owns it
            // someone else is referencing the upvalue
            let u = u.get_upvalue().unwrap();
            if matches!(u, UpValue::Open { .. }) {
                u.close(v.get());
            }
        }
        // println!("dropping {}({}),", v.get_obj_type().unwrap().name, v);
        v.put();
        *u = Value::null();
        *v = Value::null();
    }

    /// close all still referenced upvalues and drop local variables
    pub fn done(&mut self) {
        let l = &mut self.local_variables;
        l.iter_mut().for_each(|v| {
            Self::drop_local(v);
        });

        self.callable.put();

        match &self.frame {
            Frame::NativeMethodFrame(f) => {
                f.this.put();
            }
            Frame::YsCallFrame(f) => {
                if let Some(c) = f.closure {
                    c.put();
                }
            }
        }
    }
}

/// Stack frame information for debugging
#[derive(Debug, Clone)]
pub struct StackFrame {
    pub mod_name: String,
    pub function_name: String,
    pub instruction_pointer: usize,
    pub location: Option<Location>,
}

#[derive(Debug, Clone)]
pub struct Location {
    pub module_idx: usize,
    pub func_idx: usize,
    pub ip: usize,
    pub source_line: Cell<Option<u32>>
}

impl StackFrame {
    pub fn new(
        mod_name: String,
        function_name: String,
        instruction_pointer: usize,
        location: Option<Location>,
    ) -> Self {
        StackFrame {
            mod_name,
            function_name,
            instruction_pointer,
            location,
        }
    }

    pub fn format(&self) -> String {
        if let Some(loc) = self.location.as_ref() {
            if loc.source_line.get().is_none() {
                let l = Self::lookup_source_line(loc.module_idx, loc.func_idx, loc.ip);
                let line = l.unwrap_or(0);
                loc.source_line.set(Some(line));
            }
            let line = loc.source_line.get().unwrap();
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

    /// Look up the source line for a given IP in a function's line table.
    /// Returns the line whose offset is the greatest <= ip, or None if the
    /// table is empty or ip is before the first entry.
    fn lookup_source_line(module_idx: usize, func_idx: usize, ip: usize) -> Option<u32> {
        let func = cur_vm()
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

/// order matters
pub static YS_TYPES: LazyLock<[&'static YsObjectType<()>; VT_MAX as usize]> = LazyLock::new(|| {
    std::array::from_fn(|i| match i as u8 {
        VT_NULL => to_raw_type(*NULLTYPE),
        VT_INTEGER => to_raw_type(*INTEGERTYPE),
        VT_FLOAT => to_raw_type(*FLOATTYPE),
        VT_BOOL => to_raw_type(*BOOLTYPE),
        VT_CHAR => to_raw_type(*CHARTYPE),
        VT_STR => to_raw_type(*STRTYPE),
        VT_FUNC => to_raw_type(*FUNCTYPE),
        VT_NMCALL => to_raw_type(*NMCALLTYPE),
        VT_YMCALL => to_raw_type(*YMCALLTYPE),
        VT_CMCALL => to_raw_type(*CMCALLTYPE),
        VT_MODULE => to_raw_type(*MODULETYPE),
        VT_YR => to_raw_type(*YRTYPE),
        VT_TYPE => to_raw_type(*YS_TYPE_TYPE),
        VT_STRING => to_raw_type(*STRINGTYPE),
        VT_OBJECT => to_raw_type(*OBJECTTYPE),
        VT_ARRAY => to_raw_type(*ARRAYTYPE),
        VT_BYTEARRAY => to_raw_type(*BYTEARRAYTYPE),
        VT_SLICE => to_raw_type(*SLICETYPE),
        VT_CLOSURE => to_raw_type(*CLOSURETYPE),
        VT_UPVALUE => to_raw_type(*UPVALUETYPE),
        VT_RANGE => to_raw_type(*RANGETYPE),
        VT_ITERATOR => to_raw_type(*ITERATORTYPE),
        VT_ERROR => to_raw_type(*YSERRORTYPE),
        _ => unreachable!(),
    })
});

#[inline]
fn no_check_div_zero(_: &Value) -> YsResult<()> {
    Ok(())
}

#[inline]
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
        Ok(CallResult::Return(Some(
            numeric_equal(&this, &args[0]).unwrap_or(Value::bool(false)),
        )))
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

    #[method("asChar")]
    pub fn as_char(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::char(
            char::from_u32(this.get_int()? as u32)
                .ok_or(argument_error!("Invalid unicode {}", this.get_int()?))?,
        ))))
    }

    #[method]
    pub fn abs(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::int(this.get_int()?.abs()))))
    }

    #[method]
    pub fn max(this: Value, args: &[Value]) -> YsResult<CallResult> {
        numeric_max(this, args)
    }

    #[method]
    pub fn min(this: Value, args: &[Value]) -> YsResult<CallResult> {
        numeric_min(this, args)
    }
}

#[ys_type(char, "Char", VT_CHAR)]
impl CharType {
    #[method("asInt")]
    pub fn as_int(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let c = this.get_char()?;
        Ok(CallResult::Return(Some(Value::int(c as i64))))
    }

    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_char()?;
        let b = args[0].get_char()?;
        Ok(CallResult::Return(Some(Value::bool(a == b))))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_char()?;
        let b = args[0].get_char()?;
        Ok(CallResult::Return(Some(Value::bool(a < b))))
    }
}

fn numeric_max(this: Value, args: &[Value]) -> YsResult<CallResult> {
    check_args(args, 1)?;
    if numeric_less_than(&this, &args[0])?.get_bool()? {
        Ok(CallResult::Return(Some(args[0])))
    } else {
        Ok(CallResult::Return(Some(this)))
    }
}

fn numeric_min(this: Value, args: &[Value]) -> YsResult<CallResult> {
    check_args(args, 1)?;
    if numeric_less_than(&args[0], &this)?.get_bool()? {
        Ok(CallResult::Return(Some(args[0])))
    } else {
        Ok(CallResult::Return(Some(this)))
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
        Ok(CallResult::Return(Some(
            numeric_equal(&this, &args[0]).unwrap_or(Value::bool(false)),
        )))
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

    #[method]
    pub fn abs(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::float(
            this.get_float()?.abs(),
        ))))
    }

    #[method]
    pub fn max(this: Value, args: &[Value]) -> YsResult<CallResult> {
        numeric_max(this, args)
    }

    #[method]
    pub fn min(this: Value, args: &[Value]) -> YsResult<CallResult> {
        numeric_min(this, args)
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

    #[method("asInt")]
    pub fn as_int(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::int(if this.get_bool()? {
            1
        } else {
            0
        }))))
    }
}

#[ys_type(Func, "Function", VT_FUNC)]
impl FuncType {}

#[ys_type(ObjectMethodCall, "NMCall", VT_NMCALL)]
impl NMCallType {
    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let c = this.get_callable()?;
        let ret = match c {
            Callable::ObjectMeth(m) => {
                let a = key.get_str()?;
                if a == "this" {
                    m.this
                } else if a == "function" {
                    match m.method {
                        MethodCallable::Func(f) => Value::func(f),
                        MethodCallable::Method(f) => {
                            let n = m
                                .this
                                .get_obj_type()?
                                .methods_ref
                                .iter()
                                .find(|(_, i)| **i == f)
                                .unwrap();
                            Value::string((*n.0).to_owned())
                        }
                        MethodCallable::Closure(c) => c,
                    }
                } else {
                    return Err(runtime_error!(
                        "Attribute {}.{} not found",
                        this.get_obj_type()?.name,
                        a
                    ));
                }
            }
            _ => unreachable!(),
        };
        Ok(Some(ret))
    }
}

#[ys_type(ObjectMethodCall, "YMCall", VT_YMCALL)]
impl YMcallType {
    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        NMCallType::get_attr(this, key)
    }
}

#[ys_type(ObjectMethodCall, "CMCall", VT_CMCALL)]
impl CMcallType {
    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        NMCallType::get_attr(this, key)
    }
}

#[ys_type(Null, "Module", VT_MODULE)]
impl ModuleType {
    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let id = this.get_module_id()?;
        // TODO: wait for module init
        let m = cur_vm().get_module(id as usize)?;
        m.module.wait_for_init();
        Ok(m.get_exports().get(key.get_str()?).cloned())
    }
}

#[ys_type(Null, "YsRoutine", VT_YR)]
impl YrType {
    #[method("getId")]
    pub fn get_id(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let r = this.get_yr()?;
        Ok(CallResult::Return(Some(Value::int(r.id as i64))))
    }

    #[method("getName")]
    pub fn get_name(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let r = this.get_yr()?;
        Ok(CallResult::Return(Some(Value::string(r.name.clone()))))
    }
}

type Str = &'static str;
#[ys_type(Str, "StringRef", VT_STR)]
impl StrType {
    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let s1 = this.get_str()?;
        let s2 = args[0].get_str()?;
        Ok(CallResult::Return(Some(Value::bool(s1 == s2))))
    }

    #[method("+")]
    pub fn cat(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let s1 = this.get_str()?;
        let s2 = args[0].get_str()?;
        let r = s1.to_owned() + s2;
        Ok(CallResult::Return(Some(Value::string(r))))
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let s1 = this.get_str()?;
        let s2 = args[0].get_str()?;
        Ok(CallResult::Return(Some(Value::bool(s1 < s2))))
    }

    #[method("parseInt")]
    pub fn parse_int(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_str()?;
        let i = s1
            .parse::<i64>()
            .map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::int(i))))
    }

    #[method("parseFloat")]
    pub fn parse_float(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_str()?;
        let i = s1
            .parse::<f64>()
            .map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::float(i))))
    }

    #[method("parseBool")]
    pub fn parse_bool(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_str()?;
        let i = s1
            .parse::<bool>()
            .map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::bool(i))))
    }

    #[method]
    pub fn len(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s1 = this.get_str()?;
        Ok(CallResult::Return(Some(Value::int(s1.len() as i64))))
    }

    #[method("toByteArray")]
    pub fn to_byte_array(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let v = this.get_str()?.as_bytes().to_vec();
        Ok(CallResult::Return(Some(Value::byte_array(v))))
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        // careful with short strings
        fn drop_chars_iter(state: &IterState) {
            let _ = unsafe { Box::from_raw(state.state as *mut (Chars, usize)) };
        }
        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: std::ptr::null(),
                destructor: Some(drop_chars_iter),
            },
            func: None,
        };
        // allocate the iterator first, so short strings have a memory address lives long enough
        let vit = Value::iterator(it);
        let mit = vit.get_iterator()?;

        let chars = mit.source.get_str()?.chars();
        let s = Box::leak(Box::new((chars, 0usize)));
        mit.state.state = s as *const (Chars, usize) as *const ();

        Ok(vit)
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let cit = unsafe { &mut *(it.state.state as *mut (Chars, usize)) };
        if let Some(c) = cit.0.next() {
            let yr = cur_yr().unwrap();
            let stack = &mut yr.state().stack;
            stack.push(Value::int(cit.1 as i64));
            stack.push(Value::char(c));
            cit.1 += 1;
            Ok(CallResult::Return(Some(Value::bool(true))))
        } else {
            Ok(CallResult::Return(Some(Value::bool(false))))
        }
    }

    #[method("toString")]
    fn to_string(v: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(Value::string(
            v.get_str()?.to_string(),
        ))))
    }
}

#[ys_type(String, "String", VT_STRING)]
impl StringType {
    #[method("=")]
    pub fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::equal(this, args)
    }

    #[method("+")]
    pub fn cat(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::cat(this, args)
    }

    #[method("<")]
    pub fn less_than(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::less_than(this, args)
    }

    #[method("parseInt")]
    pub fn parse_int(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::parse_int(this, args)
    }

    #[method("parseFloat")]
    pub fn parse_float(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::parse_float(this, args)
    }

    #[method("parseBool")]
    pub fn parse_bool(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::parse_bool(this, args)
    }

    #[method]
    pub fn len(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::len(this, args)
    }

    #[method("toByteArray")]
    pub fn to_byte_array(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::to_byte_array(this, args)
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        StrType::iterator(this)
    }

    #[method]
    fn iter(this: Value, args: &[Value]) -> YsResult<CallResult> {
        StrType::iter(this, args)
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        StrType::iter_next(this)
    }

    #[destructor]
    fn destructor(o: &mut YsObject<String>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<String>) };
        size_of_val(&*b)
    }

    #[method("toString")]
    fn to_string(v: Value, _args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(v.get())))
    }
}

// for the macro to work
type Obj = HashMap<String, Value>;
#[ys_type(Obj, "Object", VT_OBJECT)]
impl ObjectType {
    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let h = this.get_object()?;
        let k = key.get_str()?;
        let v = h.get(k);
        if let Some(val) = v {
            if val.is(VT_FUNC) {
                return Ok(Some(Value::callable(Callable::ObjectMeth(
                    ObjectMethodCall {
                        this: this.get(),
                        method: MethodCallable::Func(val.get_func()?),
                    },
                ))?));
            } else if val.is(VT_CLOSURE) {
                return Ok(Some(Value::callable(Callable::ObjectMeth(
                    ObjectMethodCall {
                        this: this.get(),
                        method: MethodCallable::Closure(val.get()),
                    },
                ))?));
            }
            return Ok(Some(val.get()));
        }
        let tp = this.get_obj_type()?;
        if tp.methods_ref.contains_key(k) {
            return tp.load_method(this, key);
        }
        Ok(Some(Value::null()))
    }

    #[set_attr]
    fn set_attr(this: Value, key: Value, val: Value) -> YsResult<()> {
        let h = this.get_object()?;
        let k = key.get_str()?;
        let old = h.insert(k.to_string(), val.get());
        if let Some(o) = old {
            o.put();
        }
        Ok(())
    }

    #[destructor]
    fn destructor(o: &mut YsObject<Obj>) -> usize {
        let m = o.get_object();
        m.iter().for_each(|(_, v)| {
            v.put();
        });
        // drop
        let b = unsafe { Box::from_raw(o as *mut YsObject<Obj>) };
        size_of_val(&*b)
    }

    #[gc_mark]
    fn gc_mark(this: Value) -> YsResult<()> {
        let m = this.get_object()?;
        m.iter().for_each(|(_, v)| {
            gc::mark_value(*v);
        });
        Ok(())
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        let m = this.get_object()?;
        let mit = m.iter();
        fn drop_obj_iter(state: &IterState) {
            let _s = unsafe { Box::from_raw(state.state as *mut Iter<String, Value>) };
        }
        let a = Box::leak(Box::new(mit)) as *const Iter<String, Value> as *const ();
        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: a as *const (),
                destructor: Some(drop_obj_iter),
            },
            func: None,
        };
        Ok(Value::iterator(it))
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let state = unsafe { &mut *(it.state.state as *mut Iter<String, Value>) };
        if let Some(e) = state.next() {
            let yr = cur_yr().unwrap();
            let stack = &mut yr.state().stack;
            stack.push(e.1.get());
            stack.push(Value::string(e.0.clone()));
            Ok(CallResult::Return(Some(Value::bool(true))))
        } else {
            Ok(CallResult::Return(Some(Value::bool(false))))
        }
    }
}

#[ys_type(UpValue, "UpValue", VT_UPVALUE)]
impl UpValueType {
    #[destructor]
    fn destructor(o: &mut YsObject<UpValue>) -> usize {
        let v = o.get_object();
        match v {
            UpValue::Closed(v) => {
                v.put();
            }
            UpValue::Open {
                frame_index,
                slot_index,
            } => {
                let yr = cur_yr().unwrap();
                let st = yr.state();
                let frame = st.call_stack.frames.get_mut(*frame_index).unwrap();
                let (_, uv) = frame.local_variables.get_mut(*slot_index).unwrap();
                *uv = Value::null();
            }
        }
        let b = unsafe { Box::from_raw(o as *mut YsObject<UpValue>) };
        size_of_val(&*b)
    }

    #[gc_mark]
    fn gc_mark(this: Value) -> YsResult<()> {
        let u = this.get_upvalue()?;
        match u {
            UpValue::Closed(v) => {
                gc::mark_value(*v);
            }
            _ => {}
        }
        Ok(())
    }
}

#[ys_type(Closure, "Closure", VT_CLOSURE)]
impl ClosureType {
    #[destructor]
    fn destructor(o: &mut YsObject<Closure>) -> usize {
        let v = o.get_object();
        v.upvalues.iter_mut().for_each(|v| {
            v.put();
        });
        let b = unsafe { Box::from_raw(o as *mut YsObject<Closure>) };
        size_of_val(&*b)
    }

    #[gc_mark]
    fn gc_mark(this: Value) -> YsResult<()> {
        let c = this.get_closure()?;
        c.upvalues.iter().for_each(|v| gc::mark_value(*v));
        Ok(())
    }
}

struct IndexState {
    start: usize,
    end: usize,
    pos: usize,
}

impl IndexState {
    fn new(pos: usize, start: usize, end: usize) -> &'static mut Self {
        let s = Self { pos, start, end };
        Box::leak(Box::new(s))
    }

    fn destruct(i: &IterState) {
        let _s = unsafe { Box::from_raw(&mut *(i.state as *const Self as *mut Self)) };
    }
}

type Array = Vec<Value>;
#[ys_type(Array, "Array", VT_ARRAY)]
impl ArrayType {
    #[method]
    pub fn push(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_array()?;
        a.push(args[0].get());
        Ok(CallResult::Return(Some(this.get())))
    }

    #[method]
    pub fn append(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_array()?;
        let b = args[0].get_array()?;
        a.append(&mut b.iter().map(|v| v.get()).collect());
        Ok(CallResult::Return(Some(this.get())))
    }

    #[method]
    pub fn insert(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 2)?;
        let i = args[0].get_int()?;
        let a = this.get_array()?;
        if i < 0 || i as usize > a.len() {
            return Err(index_out_of_bounds_error!(
                "Index {} out of bounds, len: {}",
                i,
                a.len()
            ));
        }
        a.insert(i as usize, args[1].get());
        Ok(CallResult::Return(None))
    }

    #[method]
    pub fn pop(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_array()?;
        let v = a
            .pop()
            .ok_or_else(|| runtime_error!("pop() from empty Array"))?;
        Ok(CallResult::Return(Some(v)))
    }

    #[method]
    pub fn rev(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let a = this.get_array()?;
        let r: Vec<Value> = a.iter().rev().cloned().map(|v| v.get()).collect();
        Ok(CallResult::Return(Some(Value::array(r))))
    }

    #[method]
    pub fn len(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let a = this.get_array()?;
        Ok(CallResult::Return(Some(Value::int(a.len() as i64))))
    }

    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let int_idx = key.is_int();
        let range_idx = key.is(VT_RANGE);
        if !int_idx && !range_idx {
            return Ok(None); // let the type decide
        }
        if int_idx {
            let i = key.get_int().unwrap();
            let arr = this.get_array()?;
            if i < 0 || (i as usize) >= arr.len() {
                return Err(index_out_of_bounds_error!(
                    "Array has length {}, given index was {}",
                    arr.len(),
                    i
                ));
            }
            Ok(Some(arr[i as usize].get()))
        } else {
            let r = Self::slice(this, &[key])?;
            if let CallResult::Return(s) = r
                && let Some(ret) = s
            {
                Ok(Some(ret))
            } else {
                unreachable!()
            }
        }
    }

    #[set_attr]
    fn set_attr(this: Value, key: Value, val: Value) -> YsResult<()> {
        let a = this.get_array()?;
        let i = key
            .get_int()
            .map_err(|_| argument_error!("Array index was not an integer: {:?}", key))?;
        if i < 0 || i >= a.len() as i64 {
            return Err(index_out_of_bounds_error!(
                "Index out of bounds, index: {}, length: {}",
                i,
                a.len()
            ));
        }
        let old = a[i as usize];
        a[i as usize] = val.get();
        old.put();
        Ok(())
    }

    #[destructor]
    fn destructor(o: &mut YsObject<Array>) -> usize {
        let v = o.get_object();
        v.iter().for_each(|v| {
            v.put();
        });
        let b = unsafe { Box::from_raw(o as *mut YsObject<Array>) };
        size_of_val(&*b)
    }

    #[gc_mark]
    fn gc_mark(this: Value) -> YsResult<()> {
        let a = this.get_array()?;
        a.iter().for_each(|v| gc::mark_value(*v));
        Ok(())
    }

    fn slice(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_array()?;
        let r = args[0].get_range()?;
        if r.start < 0 || r.start >= a.len() as i64 || r.end < 0 || r.end > a.len() as i64 {
            return Err(index_out_of_bounds_error!("{:?} out of array bounds", r));
        }
        fn to_owned(s: &Slice) -> YsResult<Value> {
            let src = s.source.get_array()?;
            let r = s.range;
            let mut new = Vec::<Value>::new();
            for i in r.start as usize..r.end as usize {
                new.push(src[i].get());
            }
            Ok(Value::array(new))
        }
        let slice = Slice::new(this.get(), *r, to_owned);
        Ok(CallResult::Return(Some(Value::slice(slice))))
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: 0 as *const (),
                destructor: None,
            },
            func: None,
        };
        Ok(Value::iterator(it))
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let arr = it.source.get_array()?;
        let pos = it.state.state as usize;
        if pos >= arr.len() {
            return Ok(CallResult::Return(Some(Value::bool(false)))); // end of iterator
        }
        let yr = cur_yr().unwrap();
        let s = &mut yr.state().stack;
        s.push(Value::int(pos as i64)); // 1. value
        s.push(arr[pos].get()); // 2. position

        // let mut ret = Vec::with_capacity(2);
        // ret.push(arr[pos].get()); // 1. value
        it.state.state = (pos + 1) as *const ();
        Ok(CallResult::Return(Some(Value::bool(true))))
    }

    #[method("=")]
    fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_array()?;
        let b = args[0].get_array()?;
        Ok(CallResult::Return(Some(Value::bool(a == b))))
    }

    #[method("toByteArray")]
    fn to_byte_array(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_array()?;
        let (start, end) = check_index(a, args)?;
        let mut arr = Vec::with_capacity(end - start);
        for v in &a[start..end] {
            let b = v.get_int()? as u8;
            arr.push(b);
        }
        Ok(CallResult::Return(Some(Value::byte_array(arr))))
    }
}

fn check_index<V>(vec: &Vec<V>, args: &[Value]) -> YsResult<(usize, usize)> {
    let mut start = 0usize;
    let mut end = vec.len();
    if args.len() == 1 {
        let s;
        let e;
        if args[0].is(VT_RANGE) {
            let r = args[0].get_range().unwrap();
            s = r.start;
            e = r.end;
        } else {
            s = args[0].get_int().unwrap();
            if args.len() > 1 {
                e = args[1].get_int()?;
            } else {
                e = vec.len() as i64;
            }
        }
        if s < 0 || s as usize >= vec.len() {
            return Err(index_out_of_bounds_error!(
                "Start index out of bounds, len: {}, index: {}",
                vec.len(),
                s
            ));
        }
        if e < 0 || e as usize > vec.len() {
            return Err(index_out_of_bounds_error!(
                "End index out of bounds, len: {}, index: {}",
                vec.len(),
                e
            ));
        }
        start = s as usize;
        end = e as usize;
    }
    if end < start {
        end = start;
    }

    Ok((start as usize, end as usize))
}

type ByteArray = Vec<u8>;
#[ys_type(ByteArray, "ByteArray", VT_BYTEARRAY)]
impl ByteArrayType {
    #[method]
    pub fn push(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_byte_array()?;
        let b = args[0].get_int()?;
        a.push(b as u8);
        Ok(CallResult::Return(Some(this.get())))
    }

    #[method]
    pub fn append(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_byte_array()?;
        if args[0].is(VT_BYTEARRAY) {
            let b = args[0].get_byte_array()?;
            a.append(&mut b.clone());
        } else if args[0].is(VT_ARRAY) {
            let arr = args[0].get_array()?;
            let mut vec = Vec::with_capacity(arr.len());
            for v in args[0].get_array()? {
                vec.push(v.get_int()? as u8);
            }
            a.append(&mut vec);
        }
        Ok(CallResult::Return(Some(this.get())))
    }

    #[method]
    pub fn pop(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_byte_array()?;
        let v = a
            .pop()
            .ok_or_else(|| runtime_error!("pop() from empty ByteArray"))?;
        Ok(CallResult::Return(Some(Value::int(v as i64))))
    }

    #[method]
    pub fn insert(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 2)?;
        let i = args[0].get_int()?;
        let b = args[1].get_int()? as u8;
        let a = this.get_byte_array()?;
        if i < 0 || i as usize > a.len() {
            return Err(index_out_of_bounds_error!(
                "Index {} out of bounds, len: {}",
                i,
                a.len()
            ));
        }
        a.insert(i as usize, b);
        Ok(CallResult::Return(None))
    }

    #[method]
    pub fn len(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let a = this.get_byte_array()?;
        Ok(CallResult::Return(Some(Value::int(a.len() as i64))))
    }

    fn slice(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_byte_array()?;
        let r = args[0].get_range()?;
        if r.start < 0 || r.start >= a.len() as i64 || r.end < 0 || r.end > a.len() as i64 {
            return Err(index_out_of_bounds_error!("{:?} out of array bounds", r));
        }
        fn to_owned(s: &Slice) -> YsResult<Value> {
            let src = s.source.get_byte_array()?;
            let r = s.range;
            let mut new = Vec::<u8>::with_capacity((r.end - r.start).max(0) as usize);

            for i in r.start as usize..r.end as usize {
                new.push(src[i]);
            }
            Ok(Value::byte_array(new))
        }
        let slice = Slice::new(this.get(), *r, to_owned);
        Ok(CallResult::Return(Some(Value::slice(slice))))
    }

    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let int_idx = key.is_int();
        let range_idx = key.is(VT_RANGE);
        if !int_idx && !range_idx {
            return Ok(None); // let the type decide
        }
        if int_idx {
            let i = key.get_int().unwrap();
            let arr = this.get_byte_array()?;
            if i < 0 || (i as usize) >= arr.len() {
                return Err(index_out_of_bounds_error!(
                    "{:?} has length {}, given index was {}",
                    arr,
                    arr.len(),
                    i
                ));
            }
            Ok(Some(Value::int(arr[i as usize] as i64)))
        } else {
            let r = Self::slice(this, &[key])?;
            if let CallResult::Return(s) = r
                && let Some(ret) = s
            {
                Ok(Some(ret))
            } else {
                unreachable!()
            }
        }
    }

    #[set_attr]
    fn set_attr(this: Value, key: Value, val: Value) -> YsResult<()> {
        let a = this.get_byte_array()?;
        let i = key
            .get_int()
            .map_err(|_| argument_error!("ByteArray index was not an integer: {:?}", key))?;
        if i < 0 || i >= a.len() as i64 {
            return Err(index_out_of_bounds_error!(
                "Index out of bounds, index: {}, length: {}",
                i,
                a.len()
            ));
        }
        a[i as usize] = val.get_int()? as u8;
        Ok(())
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: 0 as *const (),
                destructor: None,
            },
            func: None,
        };
        Ok(Value::iterator(it))
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let arr = it.source.get_byte_array()?;
        let pos = it.state.state as usize;
        if pos >= arr.len() {
            return Ok(CallResult::Return(Some(Value::bool(false))));
        }
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;

        stack.push(Value::int(pos as i64));
        stack.push(Value::int(arr[pos] as i64));
        it.state.state = (pos + 1) as *const ();
        Ok(CallResult::Return(Some(Value::bool(true))))
    }

    #[method("asString")]
    fn to_string_utf8(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let b = this.get_byte_array()?;
        let (start, end) = check_index(b, args)?;
        let vec = (&b[start..end]).to_vec();
        let s = String::from_utf8(vec).map_err(|e| argument_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(Some(Value::string(s))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<ByteArray>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<ByteArray>) };
        size_of_val(&*b)
    }

    #[method("=")]
    fn equal(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let a = this.get_byte_array()?;
        let b = args[0].get_byte_array()?;
        Ok(CallResult::Return(Some(Value::bool(a == b))))
    }
}

#[ys_type(Iterator, "Iterator", VT_ITERATOR)]
impl IteratorType {
    fn call_filter(iter: Value, filter: Value, v1: Value, v2: Value) -> YsResult<CallResult> {
        let vm = cur_vm();
        let yr = cur_yr().unwrap();

        Self::push_iter_method(&vm, &yr, iter, "$filter_return", vec![v1, v2], true)?;
        vm.push_func_call(&yr, filter, vec![v1, v2], false)
    }

    #[method("$filter_return")]
    fn filter_return(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let v = stack.pop()?.get_bool()?;
        if v {
            stack.push(args[1].get());
            stack.push(args[0].get());
            Ok(CallResult::Return(Some(Value::bool(true))))
        } else {
            Self::iter_next_map_filter(this, true)
        }
    }

    #[method("$map_return")]
    fn map_return(_this: Value, args: &[Value]) -> YsResult<CallResult> {
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let r = stack.pop()?;
        stack.push(args[0].get());
        stack.push(r);
        Ok(CallResult::Return(Some(Value::bool(true))))
    }

    fn call_map(this: Value, map: Value, v1: Value, v2: Value) -> YsResult<CallResult> {
        let vm = cur_vm();
        let yr = cur_yr().unwrap();
        Self::push_iter_method(&vm, &yr, this, "$map_return", vec![v2], true)?;
        vm.push_func_call(&yr, map, vec![v1, v2], false)
    }

    #[method("$fetch_next")]
    fn fetch_next(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let i = this.get_iterator()?;
        let n = i
            .source
            .get_obj_type()?
            .iter_next
            .ok_or_else(|| vm_error!("{} is not an iterable!", this))?;
        n(if i.source.is(VT_ITERATOR) {
            i.source
        } else {
            this // the iterable expects the iterator itself, not the source
        })
    }

    #[method("$fetch_next_return_map_filter")]
    fn fetch_next_return_map_filter(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let yr = &cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let r = stack.pop()?.get_bool()?;
        if !r {
            return Ok(CallResult::Return(Some(Value::bool(false))));
        }
        let v1 = stack.pop()?;
        let v2 = stack.pop()?;
        let func = it.func.as_ref().unwrap();
        do_after(|| match func {
            IterFunc::Map(m) => {
                Self::call_map(this, *m, v1, v2)
            }
            IterFunc::Filter(m) => {
                Self::call_filter(this, *m, v1, v2)
            }
        }, || { v1.put(); v2.put(); })
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        Self::iter_next_map_filter(this, true)
    }

    fn iter_next_map_filter(this: Value, replace_cur_frame: bool) -> YsResult<CallResult> {
         let i = this.get_iterator()?;
        let vm = &cur_vm();
        let yr = &cur_yr().unwrap();
        if i.func.is_some() {
            Self::push_iter_method(vm, yr, this, "$fetch_next_return_map_filter", vec![], replace_cur_frame)?;
            Self::push_iter_method(vm, yr, this, "$fetch_next", vec![], false)
        } else {
            Self::push_iter_method(vm, yr, this, "$fetch_next", vec![], replace_cur_frame)
        }
    }

    #[method("$next")]
    fn __next(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Self::iter_next(this)
    }

    #[method]
    fn map(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        args[0].get_callable()?;
        Self::iter_func(this, IterFunc::Map(args[0].get()))
    }

    #[method]
    fn filter(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        args[0].get_callable()?;
        Self::iter_func(this, IterFunc::Filter(args[0].get()))
    }

    fn iter_func(this: Value, func: IterFunc) -> YsResult<CallResult> {
        let ret = Iterator {
            source: this.get(),
            state: IterState {
                state: std::ptr::null(),
                destructor: None,
            },
            func: Some(func),
        };
        let v = Value::iterator(ret);
        return Ok(CallResult::Return(Some(v)));
    }

    #[method("$pop_fetch_next")]
    fn pop_fetch_next(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let yr = cur_yr().unwrap();
        yr.state().stack.pop()?;
        Self::iter_next(this)
    }

     #[method("$fetch_next_return_for_each")]
    fn fetch_next_return_for_each(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let vm = &cur_vm();
        let yr = &cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let r = stack.pop()?.get_bool()?;
        if !r {
            return Ok(CallResult::Return(None)); // done
        }
        let v1 = stack.pop()?;
        let v2 = stack.pop()?;

        Self::push_iter_method(vm, yr, this, "$fetch_next_return_for_each", vec![args[0]], true).unwrap();
        Self::push_iter_method(vm, yr, this, "$pop_fetch_next", vec![], false).unwrap();
        vm.push_func_call(&cur_yr().unwrap(), args[0], vec![v1, v2], false).unwrap();

        v1.put();
        v2.put();
        Ok(CallResult::Continue)
    }

    #[method("forEach")]
    fn for_each(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        args[0].get_callable()?; // consumer
        let vm = &cur_vm();
        let yr = &cur_yr().unwrap();

        Self::push_iter_method(vm, yr, this, "$fetch_next_return_for_each", vec![args[0]], true)?;
        Self::iter_next_map_filter(this, false)
    }

    #[method("$collector_return")]
    fn collector_return(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let yr = &cur_yr().unwrap();
        let vm = &cur_vm();
        let stack = &mut yr.state().stack;
        let ctx = stack.pop()?;
        // println!("{:?}", stack.data.last().as_ref().unwrap());
        Self::push_iter_method(vm, yr, this, "$reduce", vec![ctx, args[1]], true).unwrap();
        ctx.put(); // release onwnership
        Self::iter_next_map_filter(this, false)
    }
    
    #[method("$reduce")]
    fn __reduce(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let ctx = args[0];
        let collector = args[1];
        let vm = cur_vm();
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let ok = stack.pop()?.get_bool()?;
        if !ok {
            // exhausted
            return Ok(CallResult::Return(Some(ctx.get()))); // return the context
        } else {
            // pop the values first, as the current frame will be destroyed by the following statement
            let v1 = stack.pop()?;
            let v2 = stack.pop()?;
            Self::push_iter_method(&vm, &yr, this, "$collector_return", args.to_vec(), true).unwrap();
            vm.push_func_call(&yr, collector, vec![ctx, v1, v2], false).unwrap();
            v1.put(); 
            v2.put();
        }
        Ok(CallResult::Continue)
    }

    #[method("$default_collect")]
    fn default_collect(_this: Value, args: &[Value]) -> YsResult<CallResult> {
        let ctx = args[0];
        let v1 = args[1];
        let v2 = args[2];
        let tp = ctx.get_obj_type()?;
        if tp.name() == OBJECTTYPE.name() {
            ctx.get_obj_type()?.set_attr.unwrap()(ctx, v1, v2)?;
        } else {
            ctx.get_array()?.push(v1.get());
        }
        Ok(CallResult::Return(Some(ctx.get())))
    }

    fn push_iter_method(vm: &Arc<YsVM>, yr: &Arc<YsRoutine>, this: Value, method: &str, args: Vec<Value>, replace_cur: bool) -> YsResult<CallResult> {
        let m = ITERATORTYPE
            .load_method_by_name(this, method)
            .unwrap()
            .unwrap();
        do_after(|| vm.push_func_call(&yr, m, args, replace_cur), || { m.put(); })
    }

    #[method("$collect")]
    fn __collect(this: Value, args: &[Value]) -> YsResult<CallResult> {
        let vm = cur_vm();
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let ctx;
        let a;
        if args.len() == 2 {
            ctx = args[0].get();
            a = vec![ctx, args[1]];
        } else {
            ctx = stack.pop().unwrap();
            a = vec![ctx, args[0]];
        }
        Self::push_iter_method(&vm, &yr, this, "$reduce", a, true).unwrap();
        ctx.put(); //release onwnership
        Self::iter_next_map_filter(this, false)?;
        Ok(CallResult::Continue)

    }

    fn setup_collect(this: Value, collector: Option<(Value, Value)>) -> YsResult<CallResult> {
        let vm = cur_vm();
        let yr = cur_yr().unwrap();
        let ct = ITERATORTYPE.load_method_by_name(this, "$collect").unwrap().unwrap();
        if let Some((i, c)) = collector {
            vm.push_func_call(&yr, ct, vec![c], true).unwrap();
            vm.push_func_call(&yr, i, vec![], false).unwrap();

        } else {
            let a = Value::array(Vec::new());
            let m = ITERATORTYPE
            .load_method_by_name(this, "$default_collect")
            .unwrap()
            .unwrap();
            vm.push_func_call(&yr, ct, vec![a, m], true).unwrap();
            a.put();
            m.put();
        }
        ct.put();
        
        Ok(CallResult::Continue)

    }

    #[method]
    fn collect(this: Value, args: &[Value]) -> YsResult<CallResult> {
        if args.len() == 0 {
            Self::setup_collect(this, None)
        } else {
            check_args(args, 2)?;
            args[0].get_callable()?; // initial context
            args[1].get_callable()?;
            return Self::setup_collect(this, Some((args[0], args[1])))
        }
    }

    #[method("$it_next")]
    pub fn __it_next(_this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        let ok = stack.pop()?.get_bool()?;
        if !ok {
            // exhausted
            return Err(endofiter_error!("EOI"));
        } else {
            let v1 = stack.pop()?;
            stack.pop()?.put(); // discard the auxiliary
            return Ok(CallResult::Return(Some(v1)));
        }
    }

    #[method]
    pub fn next(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        Self::push_iter_method(&cur_vm(), &cur_yr().unwrap(), this, "$it_next", vec![], true)?;
        Self::iter_next_map_filter(this, false)
    }

    #[destructor]
    fn destructor(o: &mut YsObject<Iterator>) -> usize {
        let v = o.get_object();
        if let Some(f) = &v.func {
            match f {
                IterFunc::Map(f) | IterFunc::Filter(f) => {
                    f.put();
                }
            }
        }
        if let Some(d) = v.state.destructor {
            d(&v.state);
        }
        v.source.put();
        let b = unsafe { Box::from_raw(o as *mut YsObject<Iterator>) };
        size_of_val(&*b)
    }

    #[gc_mark]
    fn gc_mark(this: Value) -> YsResult<()> {
        let a = this.get_iterator()?;
        gc::mark_value(a.source);
        if let Some(f) = &a.func {
            match f {
                IterFunc::Map(m) | IterFunc::Filter(m) => gc::mark_value(*m),
            }
        }
        Ok(())
    }
}

#[ys_type(Range, "Range", VT_RANGE)]
impl RangeType {
    #[method]
    fn rev(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let r = this.get_range()?;
        let ret = Value::range(r.rev());
        Ok(CallResult::Return(Some(ret)))
    }

    #[method("toArray")]
    fn to_array(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let r = this.get_range()?;
        let mut i = r.start;
        let mut a = Vec::with_capacity(((r.end - r.start).abs() + 1) as usize);
        loop {
            if r.step > 0 && i >= r.end || r.step < 0 && i < r.end {
                // reverse is always inclusive
                break;
            }
            a.push(Value::int(i));
            i += r.step;
        }
        Ok(CallResult::Return(Some(Value::array(a))))
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        let r = this.get_range()?;
        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: r.start as *const (),
                destructor: None,
            },
            func: None,
        };
        Ok(Value::iterator(it))
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let r = it.source.get_range()?;
        let cur: i64 = it.state.state as i64;
        if (r.step > 0 && cur > r.end || r.step < 0 && cur < r.end) || cur == r.end && !r.inclusive
        {
            return Ok(CallResult::Return(Some(Value::bool(false))));
        }
        let yr = cur_yr().unwrap();
        let stack = &mut yr.state().stack;
        stack.push(Value::int((cur - r.start).abs()));
        stack.push(Value::int(cur));
        it.state.state = (cur + r.step) as *const ();
        Ok(CallResult::Return(Some(Value::bool(true))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<Range>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<Range>) };
        size_of_val(&*b)
    }
}

#[ys_type(YsError, "Error", VT_ERROR)]
impl YsErrorType {
    #[destructor]
    fn destructor(o: &mut YsObject<YsError>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<YsError>) };
        size_of_val(&*b)
    }
}

pub struct Slice {
    source: Value,
    range: Range,
    to_owned: fn(&Self) -> YsResult<Value>,
}

impl Slice {
    pub fn new(source: Value, range: Range, to_owned: fn(&Self) -> YsResult<Value>) -> Self {
        Self {
            source,
            range,
            to_owned,
        }
    }

    pub fn to_owned(&self) -> YsResult<Value> {
        (self.to_owned)(&self)
    }

    pub fn len(&self) -> usize {
        self.range.len()
    }
}

#[ys_type(Slice, "Slice", VT_SLICE)]
impl SliceType {
    #[destructor]
    fn destructor(o: &mut YsObject<Slice>) -> usize {
        let v = o.get_object();
        v.source.put();
        let b = unsafe { Box::from_raw(o as *mut YsObject<Slice>) };
        size_of_val(&*b)
    }

    #[method("toOwned")]
    fn to_owned(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s = this.get_slice()?;
        let v = s.to_owned()?;
        Ok(CallResult::Return(Some(v)))
    }

    #[method]
    fn len(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let s = this.get_slice()?;
        let l = (s.range.end - s.range.start).max(0);
        Ok(CallResult::Return(Some(Value::int(l))))
    }

    #[get_attr]
    fn get_attr(this: Value, key: Value) -> YsResult<Option<Value>> {
        let int_idx = key.is_int();
        let range_idx = key.is(VT_RANGE);
        if !int_idx && !range_idx {
            return Ok(None); // let the type decide
        }
        let s = this.get_slice()?;
        let idx;
        let len = s.range.end - s.range.start;
        if int_idx {
            let i = key.get_int().unwrap();
            if i < 0 || i >= len {
                return Err(index_out_of_bounds_error!(
                    "Slice index out of bounds: {:?}",
                    this
                ));
            }
            idx = Value::int(i + s.range.start);
        } else {
            let i = key.get_range().unwrap();
            if i.start < 0 || i.start >= len || i.end < 0 || i.end > len {
                return Err(index_out_of_bounds_error!(
                    "Slice index out of bounds: {:?}",
                    this
                ));
            }
            idx = Value::range(Range::new(
                s.range.start + i.start,
                s.range.start + i.end,
                false,
            ));
        }
        let r = s.source.get_obj_type().unwrap().get_attr.unwrap()(s.source, idx);
        idx.put(); // release the range
        r
    }

    fn new_iter(this: Value, r: Range) -> YsResult<Value> {
        let a = this.get_slice()?;
        let len = a.len();
        if r.start < 0 || r.start as usize >= len || r.end < 0 || r.end as usize > len {
            return Err(index_out_of_bounds_error!(
                "Index out of bounds, len: {}, start: {}, end: {}",
                len,
                r.start,
                r.end
            ));
        }
        let is = IndexState::new(r.start as usize, r.start as usize, r.end as usize);

        let it = Iterator {
            source: this.get(),
            state: IterState {
                state: is as *const IndexState as *const (),
                destructor: Some(IndexState::destruct),
            },
            func: None,
        };
        Ok(Value::iterator(it))
    }

    #[iterator]
    fn iterator(this: Value) -> YsResult<Value> {
        let a = this.get_slice()?;
        Self::new_iter(this, Range::new(0, a.len() as i64, false))
    }

    #[method]
    fn iter(this: Value, _: &[Value]) -> YsResult<CallResult> {
        let it = Self::iterator(this)?;
        Ok(CallResult::Return(Some(it)))
    }

    #[iter_next]
    fn iter_next(this: Value) -> YsResult<CallResult> {
        let it = this.get_iterator()?;
        let slice = it.source.get_slice()?;
        let state = it.state.get_state::<IndexState>();
        let pos = state.pos;
        if pos >= state.end {
            return Ok(CallResult::Return(None)); // end of iterator
        }
        let mut ret = Vec::with_capacity(2);
        let idx = slice.range.start as usize + pos;
        let v = slice.source.get_obj_type().unwrap().get_attr.unwrap()(
            slice.source,
            Value::int(idx as i64),
        )?
        .unwrap();
        ret.push(v); // 1. value
        ret.push(Value::int((pos - state.start) as i64)); // 2. position
        state.pos += 1;

        Ok(CallResult::Return(Some(Value::array(ret))))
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

#[inline]
pub fn check_least_args(args: &[Value], expected: usize) -> YsResult<()> {
    if args.len() < expected {
        return Err(argument_error!(
            "Expected at least {} arguments, got {}",
            expected,
            args.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    use crate::rt::Value;

    #[test]
    fn test_object_types() {
        // let mut tp = &*INTEGERTYPE;
        // // tp.methods.extend(HashMap::new().iter());
        // let t = tp.alloc_object(1i64);

        // let i = t.get_type();

        // struct A {
        //     a: i32,
        // }
        // let a = A { a: 33 };
        // let mut oa = YsObjectType::<A>::new("A", HashMap::new()).alloc_object(a);

        // let aa = &oa;

        // if !Vec::<i32>::new().is_empty() {}
        // YsObjectType::<i64>::alloc_object(1i64, Box::leak(tp));

        // i.methods.get(k)
    }

    /// Scalar get/put used to call `get_callable()`, whose error path built a
    /// full stack trace. They must work without a current routine/VM.
    #[test]
    fn scalar_get_put_do_not_require_a_vm() {
        for v in [
            Value::null(),
            Value::int(42),
            Value::float(1.5),
            Value::bool(true),
            Value::char('x'),
            Value::string("hi".to_string()),
        ] {
            assert_eq!(v.get(), v);
            assert_eq!(v.put(), 0);
        }
    }
}
