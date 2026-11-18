use std::sync::{Condvar, Mutex};

use crate::rt::YsResult;

#[derive(Debug)]
pub struct Monitored<T> {
    mutex: Mutex<T>,
    queue: Condvar,
}

#[derive(PartialEq, Eq, Copy, Clone, Debug)]
pub enum Notify {
    All,
    One,
    None,
}

impl<T> Monitored<T> {
    pub fn new(t: T) -> Self {
        Monitored {
            mutex: Mutex::new(t),
            queue: Condvar::new(),
        }
    }

    pub fn wait_until<F>(&self, cond: F)
    where
        F: Fn(&T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        while !cond(&*l) {
            l = self.queue.wait(l).unwrap();
        }
    }

    pub fn do_mut<F>(&self, f: F, notify: Notify)
    where
        F: FnOnce(&mut T),
    {
        let mut l = self.mutex.lock().unwrap();
        f(&mut *l);
        match notify {
            Notify::All => self.queue.notify_all(),
            Notify::One => self.queue.notify_one(),
            Notify::None => {}
        }
    }

    pub fn do_read<F, R>(&self, f: F) -> R
    where
        F: Fn(&T) -> R,
    {
        let l = self.mutex.lock().unwrap();
        f(&*l)
    }
}

/// call A, if it returns an error, call F and return the error
pub fn do_on_err<A, R, F>(a: A, f: F) -> YsResult<R>
where
    A: FnOnce() -> YsResult<R>,
    F: FnOnce(),
{
    a().or_else(|e| {
        f();
        Err(e)
    })
}

/// call A, and then call F irrespective of whether A returns an error or not, returns the result of A
pub fn do_after<A, R, F>(a: A, f: F) -> YsResult<R>
where
    A: FnOnce() -> YsResult<R>,
    F: Fn(),
{
    a().and_then(|r| {
        f();
        Ok(r)
    })
    .or_else(|e| {
        f();
        Err(e)
    })
}
