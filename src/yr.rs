use std::{cell::UnsafeCell, sync::{Arc, Mutex, MutexGuard}};

use crate::{error::YsError, rt::{CallStack, Callable, Stack, Value}, vm::cur_vm, yr::YrState::{RUNNABLE, WAITING}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum YrState {
    RUNNABLE,
    RUNNING,
    WAITING,
    STOPPED,
}

#[derive(Debug, Clone)]
pub struct YrExecState {
    pub state: YrState,
    pub stack: Stack,
    pub call_stack: CallStack,
    pub ret_value: Option<Value>,
    pub error: Option<YsError>, // unhandled error

    pub exec_thread_id: i64, // -1 means any thread can execute this
    pub watchers: Vec<Arc<YsRoutine>>,
}

impl YrExecState {
    pub fn new() -> Self {
        Self {
            state: RUNNABLE,
            stack: Stack::new(),
            call_stack: CallStack::new(),
            ret_value: None,
            error: None,
            // stack_trace: Vec::new(),
            exec_thread_id: -1,
            watchers: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub struct YsRoutine {
    pub id: u64,
    pub callable: Callable,
    pub args: Vec<Value>,

    lock: Mutex<()>, // protect exec_state
    exec_state: UnsafeCell<YrExecState>,
}

unsafe impl Sync for YsRoutine {}
unsafe impl Send for YsRoutine {}

impl YsRoutine {
    pub fn new(id: u64, callable: Callable, args: Vec<Value>) -> Self {
        Self {
            id,
            callable,
            args,
            lock: Mutex::new(()),
            exec_state: UnsafeCell::new(YrExecState::new()),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap()
    }

    pub fn unlock(&self, lock: MutexGuard<()>) {
        drop(lock);
    }

    pub fn state(&self) -> &mut YrExecState {
        unsafe { &mut *self.exec_state.get() }
    }

    pub fn add_watcher(&self, w: Arc<YsRoutine>) {
        let s = self.state();
        s.watchers.push(w);
    }

    pub fn wake_up(self: &Arc<Self>) {
        {
            let _lock = self.lock();
            assert!(self.state().state == WAITING);
        }
        cur_vm().runq.enqueue(self.clone());
    }

    /// lock() was held when entering
    pub fn exit(self: &Arc<Self>) {
        let s = self.state();
        s.watchers.iter().for_each(|w| w.wake_up());
        s.watchers.clear();
    }

    pub fn wait(self: &Arc<Self>) -> YrWait {
        self.state().state = WAITING;
        YrWait{yr: self.clone()}
    }   


}

pub struct YrWait {
    yr: Arc<YsRoutine>,
}

impl YrWait {
    pub fn wakeup(self) {
        cur_vm().runq.enqueue(self.yr);
    }
}