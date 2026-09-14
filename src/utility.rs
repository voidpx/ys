use std::sync::{Condvar, Mutex};
use libc;

#[derive(Debug)]
pub struct Monitored<T> {
    mutex: Mutex<T>,
    queue: Condvar 
}

impl<T> Monitored<T> {
    pub fn new(t: T) -> Self {
        Monitored { mutex: Mutex::new(t), queue: Condvar::new() }
    }

    pub fn wait_until<F>(&self, cond: F) where F: Fn(&T) -> bool {
        let mut l = self.mutex.lock().unwrap();
        while !cond(&*l) {
            l = self.queue.wait(l).unwrap();
        }
    }

    pub fn do_mut<F>(&self, f: F, notify_all: bool) where F: FnOnce(&mut T) {
        let mut l = self.mutex.lock().unwrap();
        f(&mut *l);
        if notify_all {
            self.queue.notify_all();
        } else {
            self.queue.notify_one();
        }
    }

    pub fn do_read<F, R>(&self, f: F) -> R where F: Fn(&T) -> R {
        let l = self.mutex.lock().unwrap();
        f(&*l)
    }

}


