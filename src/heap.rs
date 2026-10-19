use std::{
    cell::UnsafeCell,
    collections::HashMap,
    sync::{RwLock, atomic::AtomicU64},
};

use crate::{
    error::YsError, rt::{
        ARRAYTYPE, BYTEARRAYTYPE, CLOSURETYPE, Closure, ITERATORTYPE, IteratorValue, OBJECTTYPE,
        RANGETYPE, RangeValue, STRINGTYPE, UPVALUETYPE, UpValue, Value, YSERRORTYPE, YsObject, YsObjectType,
    },
};

#[derive(Debug)]
pub struct Node {
    prev: *const Node,
    next: *const Node,
}

impl Node {
    pub fn new() -> Self {
        Self {prev: std::ptr::null(), next: std::ptr::null()}
    }
}

#[derive(Debug)]
pub struct LinkedList {
    head: *const Node,
    tail: *const Node,
    pub len: usize,
}

impl LinkedList {

    pub fn new() -> Self {
        let h = Box::leak(Box::new(Node::new())) as *const Node;
        Self {head: h, tail: h, len: 0}
    }

    pub fn add(&mut self, n: &mut Node) {
        let t = unsafe {
            &mut *(self.tail as *mut Node) 
        };
        t.next = n as *const Node;
        n.prev = t as *const Node;
        n.next = std::ptr::null();
        self.tail = n;
        self.len += 1;
    }

    pub fn remove(&mut self, n: &mut Node) {
        if !n.prev.is_null() {
            let p = unsafe {
                &mut *(n.prev as *mut Node)
            };
            p.next = n.next;
            if !p.next.is_null() {
                let next = unsafe {
                    &mut *(p.next as *mut Node)
                };
                next.prev = n.prev;
            }
            if std::ptr::eq(self.tail, n as *const Node) {
                self.tail = n.prev;
            }
            n.prev = std::ptr::null();
            n.next = std::ptr::null();
            self.len -= 1;
        }
        // not on the list
    }
}

impl Drop for LinkedList {
    fn drop(&mut self) {
        let _b = unsafe { Box::from_raw(self.head as *mut Node) };
    }
}
#[derive(Debug)]
pub struct Heap {
    lock: RwLock<()>,
    objects: UnsafeCell<LinkedList>,
}

impl Heap {

    pub fn new() -> Self {
        Self {
            lock: RwLock::new(()),
            objects: UnsafeCell::new(LinkedList::new()),
        }
    }

    pub fn len(&self) -> usize {
        let l = unsafe {
            &*(self.objects.get() as *const LinkedList)
        };
        l.len
    }

    pub fn alloc<T>(&self, v :T, tp: &'static YsObjectType<T>) -> &'static mut YsObject<T> {
        let _lock = self.lock.write().unwrap();
        let r = tp.alloc_object(v);
        let l = unsafe {
          &mut *self.objects.get()  
        };
        l.add(&mut r.node);
        r
    }

    pub fn free(&self, o: &mut YsObject<()>) {
        let _lock = self.lock.write().unwrap();
        let l = unsafe {
          &mut *self.objects.get()  
        };
        l.remove(&mut o.node);
        unsafe { Box::from_raw(o as *mut YsObject<()>) }; // drop
    }

    pub fn alloc_string(&self, s: String) -> &'static mut YsObject<String> {
        self.alloc(s, *STRINGTYPE)
    }

    pub fn alloc_object(&self, o: HashMap<String, Value>) -> &'static mut YsObject<HashMap<String, Value>> {
        self.alloc(o, *OBJECTTYPE)
    }

    pub fn alloc_array(&self, o: Vec<Value>) -> &'static mut YsObject<Vec<Value>> {
        self.alloc(o, *ARRAYTYPE)
    }

    pub fn alloc_byte_array(&self, o: Vec<u8>) -> &'static mut YsObject<Vec<u8>> {
        self.alloc(o, *BYTEARRAYTYPE)
    }

    pub fn alloc_closure(&self, o: Closure) -> &'static mut YsObject<Closure> {
        self.alloc(o, *CLOSURETYPE)
    }

    pub fn alloc_upvalue(&self, o: UpValue) -> &'static mut YsObject<UpValue> {
        self.alloc(o, *UPVALUETYPE)
    }

    pub fn alloc_range(&self, o: RangeValue) -> &'static mut YsObject<RangeValue> {
        self.alloc(o, *RANGETYPE)
    }

    pub fn alloc_iterator(&self, o: IteratorValue) -> &'static mut YsObject<IteratorValue> {
        self.alloc(o, *ITERATORTYPE)
    }

    pub fn alloc_error(&self, o: YsError) -> &'static mut YsObject<YsError> {
        self.alloc(o, *YSERRORTYPE)
    }

    // pub fn get_string(&self, )

    // pub fn alloc_object(&self, o: HashMap<String, Value>) -> &mut YsObject<HashMap<String, Value>> {
    //     self.alloc(o, *OBJECTTYPE)
    // }

    // pub fn alloc_object(&self, o: HashMap<String, Value>) -> &mut YsObject<HashMap<String, Value>> {
    //     self.alloc(o, *OBJECTTYPE)
    // }

    // pub fn alloc_object(&self, o: HashMap<String, Value>) -> &mut YsObject<HashMap<String, Value>> {
    //     self.alloc(o, *OBJECTTYPE)
    // }

    // pub fn alloc_object(&self, o: HashMap<String, Value>) -> &mut YsObject<HashMap<String, Value>> {
    //     self.alloc(o, *OBJECTTYPE)
    // }

    // pub fn alloc_object(&self, o: HashMap<String, Value>) -> &mut YsObject<HashMap<String, Value>> {
    //     self.alloc(o, *OBJECTTYPE)
    // }


}


// #[derive(Debug)]
// pub struct Heap_ {
//     lock: RwLock<()>,
//     pub objects: UnsafeCell<Vec<HeapObject>>,
//     pub free_list: UnsafeCell<Vec<usize>>,
//     pub allocations_since_gc: AtomicU64,
// }
unsafe impl Send for Heap {}
unsafe impl Sync for Heap {}

#[cfg(test)]
mod tests {
    use crate::heap::Heap;

    #[test]
    fn test_allocations() {

        let h = Heap::new();
        let a = h.alloc_array(Vec::new());
        let b = h.alloc_string("test".to_string());
        assert_eq!(h.len(), 2);
        
        // assert_eq!(run_script("return 42;").unwrap(), 42);
        // assert_eq!(run_script("return 0;").unwrap(), 0);
        // assert_eq!(run_script("return;").unwrap(), 0);
    }

}

// macro_rules! heap_ref_error {
//     ($($arg:tt)*) => {
//         YsError::with_kind_message(IndexOutOfBounds, format!($($arg)*))
//     };
// }

// impl Heap_ {
//     pub fn new() -> Self {
//         Self {
//             lock: RwLock::new(()),
//             objects: UnsafeCell::new(Vec::new()),
//             free_list: UnsafeCell::new(Vec::new()),
//             allocations_since_gc: AtomicU64::new(0),
//         }
//     }

//     pub fn alloc_error_value(&self, error: YsError) -> Value {
//         Value::ErrorRef(self.alloc_error(error))
//     }

//     pub fn alloc_error(&self, error: YsError) -> usize {
//         let e = YSERRORTYPE.alloc_object(error);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(e)))
//     }

//     pub fn alloc_upvalue(&self, v: UpValue) -> usize {
//         let o = UPVALUETYPE.alloc_object(v);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_string_value(&self, s: String) -> Value {
//         Value::StringRef(self.alloc_string(s))
//     }

//     pub fn alloc_string(&self, s: String) -> usize {
//         let o = STRINGTYPE.alloc_object(s);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_object_value(&self) -> Value {
//         Value::ObjectRef(self.alloc_object())
//     }

//     pub fn alloc_object(&self) -> usize {
//         let o = OBJECTTYPE.alloc_object(HashMap::new());
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_array_value(&self, array: Vec<Value>) -> Value {
//         Value::ArrayRef(self.alloc_array(array))
//     }
//     pub fn alloc_array(&self, array: Vec<Value>) -> usize {
//         let o = ARRAYTYPE.alloc_object(array);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_byte_array_value(&self, bytes: Vec<u8>) -> Value {
//         Value::ByteArrayRef(self.alloc_byte_array(bytes))
//     }

//     pub fn alloc_byte_array(&self, bytes: Vec<u8>) -> usize {
//         let o = BYTEARRAYTYPE.alloc_object(bytes);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_closure_value(&self, closure: Closure) -> Value {
//         Value::ClosureRef(self.alloc_closure(closure))
//     }

//     pub fn alloc_closure(&self, closure: Closure) -> usize {
//         let o = CLOSURETYPE.alloc_object(closure);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_range_value(&self, range: RangeValue) -> Value {
//         Value::RangeRef(self.alloc_range(range))
//     }

//     pub fn alloc_range(&self, range: RangeValue) -> usize {
//         let o = RANGETYPE.alloc_object(range);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_iterator_value(&self, iter: IteratorValue) -> Value {
//         Value::IteratorRef(self.alloc_iterator(iter))
//     }

//     pub fn alloc_iterator(&self, iter: IteratorValue) -> usize {
//         let o = ITERATORTYPE.alloc_object(iter);
//         self.alloc(HeapObject::Object(YsObject::move_to_raw(o)))
//     }

//     pub fn alloc_opaque_value(&self, o: YsObject<()>) -> Value {
//         Value::OpaqueRef(self.alloc_opaque(o))
//     }

//     pub fn alloc_opaque(&self, o: YsObject<()>) -> usize {
//         self.alloc(HeapObject::Object(o))
//     }

//     fn alloc(&self, obj: HeapObject) -> usize {
//         let _lock = self.lock.write().unwrap();
//         let objects = unsafe { &mut *self.objects.get() };
//         let free_list = unsafe { &mut *self.free_list.get() };
//         self.allocations_since_gc
//             .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
//         if let Some(idx) = free_list.pop() {
//             objects[idx] = obj;
//             idx
//         } else {
//             let idx = objects.len();
//             objects.push(obj);
//             idx
//         }
//     }

//     pub fn get_heap_object_raw(&self, idx: usize) -> Result<&mut YsObject<()>, YsError> {
//         let o = self.get_heap_obj(idx)?;
//         o.get_object_raw()
//     }

//     fn get_heap_obj(&self, idx: usize) -> YsResult<&mut HeapObject> {
//         let o = unsafe { &mut *self.objects.get() }
//             .get_mut(idx)
//             .ok_or_else(|| heap_ref_error!("Heap index {} is out of bounds", idx))?;
//         Ok(o)
//     }

//     pub fn get_heap_object<T>(&self, idx: usize) -> Result<&mut YsObject<T>, YsError> {
//         let o = self.get_heap_obj(idx)?;
//         o.get_object()
//     }

//     pub fn get_error(&self, idx: usize) -> Result<&mut YsError, YsError> {
//         Ok(self.get_heap_object::<YsError>(idx)?.get_object())
//     }

//     pub fn get_upvalue(&self, idx: usize) -> Result<&mut UpValue, YsError> {
//         Ok(self.get_heap_object::<UpValue>(idx)?.get_object())
//     }

//     pub fn get_string(&self, idx: usize) -> Result<&mut String, YsError> {
//         Ok(self.get_heap_object::<String>(idx)?.get_object())
//     }

//     pub fn get_object(&self, idx: usize) -> Result<&mut HashMap<String, Value>, YsError> {
//         Ok(self
//             .get_heap_object::<HashMap<String, Value>>(idx)?
//             .get_object())
//     }

//     pub fn get_byte_array(&self, idx: usize) -> Result<&mut Vec<u8>, YsError> {
//         Ok(self.get_heap_object::<Vec<u8>>(idx)?.get_object())
//     }

//     pub fn get_array(&self, idx: usize) -> Result<&mut Vec<Value>, YsError> {
//         Ok(self.get_heap_object::<Vec<Value>>(idx)?.get_object())
//     }

//     pub fn get_closure(&self, idx: usize) -> Result<&mut Closure, YsError> {
//         Ok(self.get_heap_object::<Closure>(idx)?.get_object())
//     }

//     pub fn get_range(&self, idx: usize) -> Result<&mut RangeValue, YsError> {
//         Ok(self.get_heap_object::<RangeValue>(idx)?.get_object())
//     }

//     pub fn get_iterator(&self, idx: usize) -> Result<&mut IteratorValue, YsError> {
//         Ok(self.get_heap_object::<IteratorValue>(idx)?.get_object())
//     }
// }
