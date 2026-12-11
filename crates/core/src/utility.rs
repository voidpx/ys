use std::{sync::{Condvar, Mutex}, time::Duration};

use crate::{rt::YsResult, vm::cur_yr};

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

    pub fn do_once_notify_and_wait_until<A, F>(&self, a: A, notify: Notify, cond: F)
    where
        A: FnOnce(),
        F: Fn(&mut T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        a();
        match notify {
            Notify::All => self.queue.notify_all(),
            Notify::One => self.queue.notify_one(),
            Notify::None => {}
        }
        while !cond(&mut *l) {
            l = self.queue.wait(l).unwrap();
        }
    }

    pub fn wait_until_after_do<F, A>(&self, cond: F, a: A)
    where
        F: Fn(&mut T) -> bool,
        A: FnOnce(&mut T)
    {
        let mut l = self.mutex.lock().unwrap();
        while !cond(&mut *l) {
            l = self.queue.wait(l).unwrap();
        }
        a(&mut *l);
    }

    pub fn do_and_wait_until<A, F>(&self, a: A, cond: F)
    where
        A: FnOnce(&mut T),
        F: Fn(&mut T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        a(&mut *l);
        while !cond(&mut *l) {
            l = self.queue.wait(l).unwrap();
        }
    }

    pub fn wait_until_poll<F>(&self, cond: F, poll_interval: Option<Duration>)
    where
        F: Fn(&mut T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        while !cond(&mut *l) {
            if let Some(t) = poll_interval {
                l = self.queue.wait_timeout(l, t).unwrap().0;
            } else {
                l = self.queue.wait(l).unwrap();
            }
        }
    }

    #[inline]
    pub fn wait_until<F>(&self, cond: F)
    where
        F: Fn(&mut T) -> bool,
    {
        self.wait_until_poll(cond, None);
    }

    pub fn do_mut<F, R>(&self, f: F, notify: Notify) -> R
    where
        F: FnOnce(&mut T) -> R,
    {
        let mut l = self.mutex.lock().unwrap();
        let r = f(&mut *l);
        match notify {
            Notify::All => self.queue.notify_all(),
            Notify::One => self.queue.notify_one(),
            Notify::None => {}
        }
        r
    }

    /// notify without holding the mutex
    pub fn notify(&self, n: Notify) {
        match n {
            Notify::All => self.queue.notify_all(),
            Notify::One => self.queue.notify_one(),
            _ => {}
        }
    }

    pub fn notify_and_wait_until<F>(&self, n: Notify, cond: F) 
    where
        F: Fn(&mut T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        match n {
            Notify::All => self.queue.notify_all(),
            Notify::One => self.queue.notify_one(),
            _ => {}
        }
        while !cond(&mut *l) {
            l = self.queue.wait(l).unwrap();
        }
    }

    pub fn do_notify_if<F>(&self, f: F, notify: Notify)
    where
        F: FnOnce(&mut T) -> bool,
    {
        let mut l = self.mutex.lock().unwrap();
        let r = f(&mut *l);
        if r {
            match notify {
                Notify::All => self.queue.notify_all(),
                Notify::One => self.queue.notify_one(),
                Notify::None => {}
            }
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
    F: FnOnce(),
{
    let r = a();
    f();
    r
}

pub fn do_with_cur_yr_unlocked<F, R>(f: F) -> R
where F: FnOnce() -> R
{
    let cyr = cur_yr();
    let was_locked = if let Some(r) = cyr.as_ref() {
        r.unlock() // release lock so others can read
    } else {
        false
    };
    let ret = f();

    if was_locked {
        cyr.unwrap().lock_and_hold(); // release lock so others can read
    }

    ret
}