use std::{
    cell::UnsafeCell,
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use crate::{
    error::YsError,
    rt::{CallStack, Stack, StackFrame, StackTrace, Value, YsResult},
    runtime_error,
    vm::{cur_vm, cur_yr},
    yr::YrState::{Runnable, Waiting},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum YrState {
    Runnable, // on runq
    Running,  // executing, not on runq
    Waiting,  // waiting, not on runq
    Stopped,  // stopped, not on runq
}

#[derive(Debug)]
pub struct YrExecState {
    pub callable: Value,
    pub args: Vec<Value>,

    pub state: YrState,
    pub stack: Stack,
    pub call_stack: CallStack,
    pub ret_value: Option<Value>,
    pub error: Option<YsError>, // unhandled error

    pub exec_thread_id: i64, // -1 means any thread can execute this
    pub watchers: Vec<Arc<YsRoutine>>,
    /// Identifier of the `call_func` continuation that suspended this routine
    /// (0 = none). Only that continuation can resume it, since it knows the
    /// call-stack frame to stop at.
    pub resume_ctx: u64,

    // lock holder
    lock: Option<MutexGuard<'static, ()>>,
}

impl YrExecState {
    pub fn new(callable: Value, args: Vec<Value>) -> Self {
        Self {
            state: Runnable,
            stack: Stack::new(),
            call_stack: CallStack::new(),
            ret_value: None,
            error: None,
            // stack_trace: Vec::new(),
            exec_thread_id: -1,
            watchers: Vec::new(),
            resume_ctx: 0,

            callable,
            args,

            lock: None,
        }
    }
}

#[derive(Debug)]
pub struct YsRoutine {
    pub id: u64,
    // debug
    pub name: String,

    lock: Mutex<()>, // protect exec_state
    exec_state: UnsafeCell<YrExecState>,

    pub rc: AtomicU64,
}

impl Drop for YsRoutine {
    fn drop(&mut self) {
        let s = self.state();
        s.callable.put();
        s.args.iter().for_each(|v| {
            v.put();
        });
        if let Some(ret) = s.ret_value {
            ret.put();
        }
    }
}

unsafe impl Sync for YsRoutine {}
unsafe impl Send for YsRoutine {}

impl YsRoutine {
    pub fn new(callable: Value, args: Vec<Value>) -> Self {
        Self {
            id: 0,

            name: cur_vm().ys_routines.do_read(|m| format!("yr{}", m.len())),

            lock: Mutex::new(()),
            exec_state: UnsafeCell::new(YrExecState::new(callable, args)),

            rc: AtomicU64::new(1),
        }
    }

    pub fn get(&self) -> &YsRoutine {
        self.rc.fetch_add(1, Relaxed);
        self
    }

    pub fn get_ref_count(&self) -> u64 {
        self.rc.load(Relaxed)
    }

    pub fn put(&self) -> u64 {
        let c = self.rc.fetch_sub(1, Relaxed);
        if c == 1 {
            // we are the only one holding it
            cur_vm().remove_yr(self.id);
            0
        } else if c == 0 {
            unreachable!() // we didn't hold this, BUG!!
        } else {
            c - 1
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap()
    }

    pub fn lock_and_hold(&self) {
        let lock = self.lock.lock().unwrap();
        self.state().lock = Some(unsafe { std::mem::transmute(lock) });
    }

    pub fn unlock(&self) -> bool {
        let lock = self.state().lock.take();
        lock.is_some()
        // drop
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
            assert!(self.state().state == Waiting);
        }
        cur_vm().enqueue(self.clone());
    }

    /// lock() was held when entering
    pub fn exit(self: &Arc<Self>) {
        let s = self.state();
        s.watchers.iter().for_each(|w| w.wake_up());
        s.watchers.clear();
    }

    pub fn wait(self: &Arc<Self>) -> YrWait {
        self.state().state = Waiting;
        YrWait { yr: self.clone() }
    }

    pub fn stack_trace(&self) -> YsResult<StackTrace> {
        let mut st = Vec::new();
        for frame in &self.state().call_stack.frames {
            // TODO: only lookup source lines when needed
            let f = match &frame.frame {
                crate::rt::Frame::NativeMethodFrame(f) => StackFrame::new(
                    f.this.get_obj_type()?.name().to_string(),
                    f.func_name.to_string(),
                    0,
                    Some(0),
                ),
                crate::rt::Frame::YsCallFrame(f) => {
                    let sl = Self::lookup_source_line(f.module_idx, f.func_index, f.ip);
                    StackFrame::new(f.module.name.clone(), f.function_name.clone(), f.ip, sl)
                }
            };
            st.push(f);
        }
        Ok(StackTrace::new(st))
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

pub struct YrWait {
    yr: Arc<YsRoutine>,
}

impl YrWait {
    pub fn wakeup(self) {
        // eprintln!("waking up {}", self.yr.id);
        cur_vm().enqueue(self.yr);
    }
}

// pub struct WaitQueue {
//     q: Mutex<VecDeque<YrWait>>

// }

// impl WaitQueue {
//     pub fn new() -> Self {
//         Self {q: Mutex::new(VecDeque::new())}
//     }

//     /// add the current yr to the wait queue, waiting for someone else to wake it up
//     pub fn wait(&self) -> YsResult<()> {
//         let yr = cur_yr().ok_or_else(|| runtime_error!("wait() called without a Y routine"))?;
//         let w = yr.wait();
//         let mut q = self.q.lock().unwrap();
//         q.push_back(w);
//         Ok(())
//     }

//     pub fn wakeup_one(&self) -> bool {
//         let mut q = self.q.lock().unwrap();
//         if q.is_empty() {
//             return false; // no one is wating?
//         }
//         let y = q.pop_front().unwrap();
//         y.wakeup();
//         true
//     }
// }

pub struct WaitQueue {
    q: VecDeque<YrWait>,
}

impl WaitQueue {
    pub fn new() -> Self {
        Self { q: VecDeque::new() }
    }

    /// add the current yr to the wait queue, waiting for someone else to wake it up
    pub fn wait(&mut self) -> YsResult<()> {
        let yr = cur_yr().ok_or_else(|| runtime_error!("wait() called without a Y routine"))?;
        let w = yr.wait();
        self.q.push_back(w);
        Ok(())
    }

    pub fn wakeup_one(&mut self) -> bool {
        if self.q.is_empty() {
            return false; // no one is wating?
        }
        let y = self.q.pop_front().unwrap();
        y.wakeup();
        true
    }

    pub fn wakeup_all(&mut self) {
        while let Some(y) = self.q.pop_front() {
            y.wakeup();
        }
    }

    pub fn len(&self) -> usize {
        self.q.len()
    }
}
