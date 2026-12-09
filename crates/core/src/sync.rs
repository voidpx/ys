use std::{
    cell::UnsafeCell,
    collections::{HashMap, VecDeque},
    sync::{Arc, LazyLock, Mutex},
};

use ys_macros::{native_module, ys_type};

use crate::{
    module::{ExFunction, ExModule},
    native::NATIVE_MODULE_INTERPRETER,
    rt::{CallResult, VT_OPAQUE, Value, YsObject, YsObjectType, YsResult, check_args},
    runtime_error,
    utility::do_on_err,
    vm::YsVM,
    yr::WaitQueue,
};

pub struct Channel {
    capacity: usize,
    lock: Mutex<()>,
    rwq: UnsafeCell<WaitQueue>,
    wwq: UnsafeCell<WaitQueue>,
    q: UnsafeCell<VecDeque<Value>>,
    closed: bool,
}

unsafe impl Send for Channel {}
unsafe impl core::marker::Sync for Channel {}

impl Channel {
    pub fn new(cap: usize) -> Self {
        Self {
            capacity: cap,
            lock: Mutex::new(()),
            rwq: UnsafeCell::new(WaitQueue::new()),
            wwq: UnsafeCell::new(WaitQueue::new()),
            q: UnsafeCell::new(VecDeque::with_capacity(cap)),
            closed: false,
        }
    }

    #[inline]
    fn get_rwq(&self) -> &mut WaitQueue {
        unsafe { &mut *self.rwq.get() }
    }

    #[inline]
    fn get_wwq(&self) -> &mut WaitQueue {
        unsafe { &mut *self.wwq.get() }
    }

    pub fn enqueue(&self, v: Value) -> YsResult<bool> {
        let _lock = self.lock.lock().unwrap();
        let q = unsafe { &mut *self.q.get() };
        let r = if q.len() >= self.capacity {
            let wq = self.get_wwq();
            wq.wait()?;
            Ok(false)
        } else {
            q.push_back(v);
            Ok(true)
        };
        let rwq = self.get_rwq();
        rwq.wakeup_one();
        r
    }

    pub fn dequeue(&self) -> YsResult<Option<Value>> {
        let _lock = self.lock.lock().unwrap();
        let q = unsafe { &mut *self.q.get() };
        let r = if q.len() == 0 {
            let rwq = self.get_rwq();
            rwq.wait()?;
            Ok(None)
        } else {
            let v = q.pop_front().unwrap();
            Ok(Some(v))
        };
        let wwq = self.get_wwq();
        wwq.wakeup_one();
        r
    }

    pub fn close(&mut self) {
        let _lock = self.lock.lock().unwrap();
        self.closed = true;
        let rwq = self.get_rwq();
        let wwq = self.get_wwq();
        rwq.wakeup_all();
        wwq.wakeup_all();
    }

    pub fn len(&self) -> usize {
        let _lock = self.lock.lock().unwrap();
        unsafe { &*self.q.get() }.len()
    }
}

#[ys_type(Channel, "Channel")]
impl ChannelType {
    #[method]
    fn send(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let ch = this.get_heap_obj::<Channel>()?.get_object();
        if ch.closed {
            return Err(runtime_error!("Unable to send to closed channel"));
        }
        let r = do_on_err(
            || ch.enqueue(args[0].get()),
            || {
                args[0].put();
            },
        )?;
        if !r {
            return Ok(CallResult::Restart);
        }
        Ok(CallResult::Return(None))
    }

    #[method]
    fn recv(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let ch = this.get_heap_obj::<Channel>()?.get_object();
        if ch.closed {
            return Err(runtime_error!("Unable to receive from closed channel"));
        }
        let v = ch.dequeue()?;
        if v.is_none() {
            return Ok(CallResult::Restart);
        }
        Ok(CallResult::Return(v))
    }

    #[method("isClosed")]
    fn is_closed(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let ch = this.get_heap_obj::<Channel>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(ch.closed))))
    }

    #[method]
    fn close(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let ch = this.get_heap_obj::<Channel>()?.get_object();
        if !ch.closed {
            ch.close();
        }
        Ok(CallResult::Return(None))
    }

    #[method]
    fn len(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let ch = this.get_heap_obj::<Channel>()?.get_object();
        if ch.closed {
            return Err(runtime_error!("Channel was closed"));
        }
        Ok(CallResult::Return(Some(Value::int(ch.len() as i64))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<Channel>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<Channel>) };
        let o = b.get_object();
        o.close();
        size_of_val(&*b)
    }
}

pub struct Sync;

#[native_module]
impl Sync {
    #[native("Channel")]
    fn new_channel(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let mut cap = 16usize;
        if args.len() > 0 {
            cap = args[0].get_int()? as usize;
        }
        let ch = Channel::new(cap);
        let v = Value::new_heap_obj(ch, *CHANNELTYPE);
        Ok(CallResult::Return(Some(v)))
    }
}
