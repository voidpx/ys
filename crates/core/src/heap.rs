use std::{
    cell::{Cell, UnsafeCell}, collections::HashSet, mem::offset_of, sync::{RwLock, atomic::Ordering::{Acquire, Release}}, vec,
};

use crate::{rt::{
        YsObject, YsObjectType,
    }, vm::{YsVMConfig, cur_vm}}
;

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
                &mut *(
                    n.prev as *mut Node)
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
// #[derive(Debug)]
pub struct Heap {
    lock: RwLock<()>,
    objects: UnsafeCell<LinkedList>,
    swiping: Cell<bool>,
    swiped: UnsafeCell<HashSet<usize>>,
    gc_threshold: u32,
}

impl Heap {

    pub fn swipe(&self) {
        // run in a single thread with all other threads waiting.
        // let _lock = self.lock.write().unwrap();
        self.swiping.set(true);
        let l = unsafe {
            &*(self.objects.get() as *const LinkedList)
        };
        let mut collect = vec![];
        let mut p = unsafe {
            &*l.head
        }.next;
        while !p.is_null() {
            let off = offset_of!(YsObject<()>, node);
            let o = unsafe { p.cast::<u8>().sub(off).cast::<YsObject<()>>() };
            let r = unsafe { &mut *(o as *mut YsObject<()>) };
            if !r.gc_marked {
                collect.push(r);
            }
            p = unsafe { &*p }.next;
        }
        while !collect.is_empty() {
            let r = collect.pop().unwrap();

            let s = unsafe {
                &mut *self.swiped.get()   
            };
            if !s.contains(&(r as *const YsObject<()> as usize)) {
                s.insert(r as *const YsObject<()> as usize);
                self.free(r);
            }
        }
       
        unsafe {
            &mut *self.swiped.get()   
        }.clear();
        self.swiping.set(false);
        
        // clear the mark flag
        let mut p = unsafe {
            &*l.head
        }.next;
        while !p.is_null() {
            let o = unsafe { p.cast::<u8>().sub(offset_of!(YsObject<()>, node)).cast::<YsObject<()>>() };
            let r = unsafe { &mut *(o as *mut YsObject<()>) };
            r.gc_marked = false;
            p = unsafe { &*p }.next;
            
        }
    }

    pub fn visit(&self, f: impl Fn(&YsObject<()>)) {
        let _lock = self.lock.read().unwrap();
        let l = unsafe {
            &*(self.objects.get() as *const LinkedList)
        };
        let mut p = unsafe {
            &*l.head
        }.next;
        while !p.is_null() {
            let o = unsafe { p.cast::<u8>().sub(offset_of!(YsObject<()>, node)).cast::<YsObject<()>>() };
            let r = unsafe { &*o };
            f(r);
            p = unsafe { &*p }.next;
        }
    }

    pub fn new(config: &YsVMConfig) -> Self {
        Self {
            lock: RwLock::new(()),
            objects: UnsafeCell::new(LinkedList::new()),
            swiping: Cell::new(false),
            swiped: UnsafeCell::new(HashSet::new()),
            gc_threshold: config.gc_threshold
        }
    }

    pub fn len(&self) -> usize {
        let l = unsafe {
            &*(self.objects.get() as *const LinkedList)
        };
        l.len
    }

    pub fn alloc<T>(&self, v :T, tp: &'static YsObjectType<T>) -> &'static mut YsObject<T> {
        if self.len() > self.gc_threshold as usize {
            cur_vm().kick_gc();
        }
        let ret = {
            let _lock = self.lock.write().unwrap();
            let r = tp.alloc_object(v);
            let l = unsafe {
              &mut *self.objects.get()  
            };
            // println!("allocated heap object: {:?}, type: {}", r as *const YsObject<T> as usize, tp.name());
            l.add(&mut r.node);
            r
        };
        ret
    }

    pub fn free<T>(&self, o: &mut YsObject<T>) {
        {
            let _lock = self.lock.write().unwrap();
            let l = unsafe {
              &mut *self.objects.get()  
            };
            l.remove(&mut o.node);
        }
        let tp = o.get_type();
        tp.free_object(o);
    }

    pub fn get<'a, T>(&self, o: &'a YsObject<T>) -> &'a YsObject<T> {
        let c = o.rc.fetch_add(1, Acquire);
        assert!(c > 0);
        o
    }

    pub fn put<T>(&self, o: &mut YsObject<T>) -> u64 {
        let s = unsafe {
            &mut *self.swiped.get()   
        };
        if self.swiping.get() && s.contains(&(o as *const YsObject<T> as usize)){
            // already swiped
            return 0;
}
        // caller holds a &self, so RC must be > 0, otherwise there is a bug in the caller.
        let c = o.rc.fetch_sub(1, Release);
        assert!(c > 0);
        if c == 1 {
            if self.swiping.get() {
                s.insert(o as *const YsObject<T> as usize);
            }
            // rc 1->0: release, must be only called once.
            self.free(o);
        }
        c - 1 // return the current ref count, 0 means the object is released.
    }
   
}


unsafe impl Send for Heap {}
unsafe impl Sync for Heap {}

#[cfg(test)]
mod tests {
    use crate::heap::Heap;

    #[test]
    fn test_allocations() {

        // let h = Heap::new();
        // let a = h.alloc_array(Vec::new());
        // let b = h.alloc_string("test".to_string());
        // assert_eq!(h.len(), 2);
        
    }

}
