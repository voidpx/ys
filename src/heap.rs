use std::{
    cell::UnsafeCell, mem::offset_of, sync::RwLock,
};

use crate::
    rt::{
        YsObject, YsObjectType,
    }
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

    pub fn swipe(&self) {
        let _lock = self.lock.write().unwrap();
        let l = unsafe {
            &*(self.objects.get() as *const LinkedList)
        };
        let mut p = unsafe {
            &*l.head
        }.next;
        while !p.is_null() {
            let o = unsafe { p.cast::<u8>().sub(offset_of!(YsObject<()>, node)).cast::<YsObject<()>>() };
            let r = unsafe { &*o };
            if !r.gc_marked {
                
            }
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
        
        // assert_eq!(run_script("return 42;").unwrap(), 42);
        // assert_eq!(run_script("return 0;").unwrap(), 0);
        // assert_eq!(run_script("return;").unwrap(), 0);
    }

}
