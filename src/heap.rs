use std::{cell::UnsafeCell, collections::HashMap, fs::File, sync::{Arc, RwLock, atomic::AtomicU64}};

use crate::{error::{YsError, YsErrorKind::IndexOutOfBounds}, 
    rt::{Closure, HeapObject, IteratorValue, RangeValue, UpValue, Value}, 
    vm::{YsVM, cur_vm}};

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

    pub fn alloc_file(&self, file: File) -> usize {
        self.alloc(HeapObject::File(file))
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
            .ok_or_else(|| YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is out of bounds", idx)))
    }


    pub fn get_error(&self, idx: usize) -> Result<&mut YsError, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Error(e) => Ok(e),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not an Error", idx))),
        }
    }

    pub fn get_upvalue(&self, idx: usize) -> Result<&mut UpValue, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::UpValue(s) => Ok(s),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not an UpValue", idx))),
        }
    }

    pub fn get_string(&self, idx: usize) -> Result<&mut String, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::String(s) => Ok(s),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not a String", idx))),
        }
    }

    pub fn get_file(&self, idx: usize) -> Result<&mut File, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::File(s) => Ok(s),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not a File", idx))),
        }
    }

    pub fn get_object(&self, idx: usize) -> Result<&mut HashMap<String, Value>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Object(map) => Ok(map),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not an Object", idx))),
        }
    }

    pub fn get_byte_array(&self, idx: usize) -> Result<&mut Vec<u8>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::ByteArray(bytes) => Ok(bytes),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not a ByteArray", idx))),
        }
    }

    pub fn get_array(&self, idx: usize) -> Result<&mut Vec<Value>, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Array(array) => Ok(array),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not an Array", idx))),
        }
    }

    pub fn get_closure(&self, idx: usize) -> Result<&mut Closure, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Closure(closure) => Ok(closure),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not a Closure", idx))),
        }
    }

    pub fn get_range(&self, idx: usize) -> Result<&mut RangeValue, YsError> {
         match self.get_heap_object(idx)? {
            HeapObject::Range(closure) => Ok(closure),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not a Range", idx))),
        }
    }

    pub fn get_iterator(&self, idx: usize) -> Result<&mut IteratorValue, YsError> {
        match self.get_heap_object(idx)? {
            HeapObject::Iterator(it) => Ok(it),
            _ => Err(YsError::with_kind_message(IndexOutOfBounds, format!("Heap index {} is not an Iterator", idx))),
        }
    }

}