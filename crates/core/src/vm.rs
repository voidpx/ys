use std::{
    cell::{RefCell, UnsafeCell},
    collections::{HashMap, VecDeque},
    num::NonZero,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, RwLock,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release, SeqCst},
        },
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::{
    argument_error, builtin, error::{
        YsError,
        YsErrorKind::{CustomError, RuntimeError, VMError},
    }, event::start_event_poller, file, gc, heap::Heap, json, mloader::{ModuleLoader, YS_MLOADER}, module::{Constant, ExceptionEntry, Function, Module}, native::{self, NATIVE_MODULE_LOADER}, net, opcodes::OpCode, os, rt::{
        CallFrame, CallResult, CallStack, Callable, Closure, Frame, Func, PendingFinally, Range,
        Stack, UpValue, VT_ERROR, VT_YR, Value, YsCallFrame, YsResult,
    }, runtime_error, sync, time, type_error, utility::{
        Monitored,
        Notify::{self},
        do_after, do_on_err, do_with_cur_yr_unlocked,
    }, vm::YsThreadState::{Parked, Running}, vm_error, yr::{
        YrExecState,
        YrState::{self, Runnable, Stopped, Waiting},
        YsRoutine,
    },
};

pub type EvalResult = YsResult<Value>;
pub type FuncId = usize;

/// Pluggable module for the vm(e.g. to implement REPL), if one is configured, the vm will call the [`next`] function after finishing
/// executing, next() should extend the module and return the next function index and the vm will continue
/// executing that function, and go back again after finishing.
pub trait InteractiveModule: Send + Sync + std::fmt::Debug {
    /// Inform of the current result and returns the next function to execute
    fn next(&self, ret: EvalResult) -> Option<FuncId>;
}

/// State handed to a [`Debugger`] before an instruction executes.
///
/// The debugger may inspect (and mutate) the stack and call frames, then return
/// when it wants execution to continue. Blocking here pauses the routine; the
/// VM holds the routine's lock while the hook runs.
pub struct DebugContext<'a> {
    pub vm: &'a Arc<YsVM>,
    pub yr: &'a Arc<YsRoutine>,
    pub call_stack: &'a mut CallStack,
    pub stack: &'a mut Stack,
}

/// Instruction-level debugger hook.
///
/// `before_instruction` is invoked once per YS instruction, immediately before
/// it executes, from the routine's executing thread. Native calls are not
/// reported.
pub trait Debugger: Send + Sync + std::fmt::Debug {
    fn before_instruction(&self, ctx: DebugContext<'_>);
}

/// Destination for the program's `print`/`println` output.
///
/// The CLI writes to stdout, while a debug adapter forwards output as protocol
/// events (stdout is reserved for the protocol channel).
pub trait OutputSink: Send + Sync + std::fmt::Debug {
    fn write(&self, text: &str, newline: bool);

    /// Report an interpreter error (a runtime failure) to the user.
    fn write_stderr(&self, text: &str) {
        eprint!("{text}");
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LoadedModule {
    pub module: &'static Module,
    pub exports: &'static UnsafeCell<HashMap<String, Value>>,
}

impl LoadedModule {
    pub fn new(module: &'static Module) -> Self {
        Self {
            module,
            exports: Box::leak(Box::new(UnsafeCell::new(HashMap::new()))),
        }
    }

    pub fn add_export(&self, name: String, v: Value) -> &Self {
        let m = unsafe { &mut *self.exports.get() };
        m.insert(name, v);
        self
    }
    pub fn get_exports(&self) -> &HashMap<String, Value> {
        let m = unsafe { &mut *self.exports.get() };
        m
    }
}

#[derive(Debug, Clone)]
pub struct ModuleList {
    pub modules: Vec<LoadedModule>,
    pub module_refs: HashMap<String, usize>,
    pub path_refs: HashMap<String, usize>,
}

impl ModuleList {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            module_refs: HashMap::new(),
            path_refs: HashMap::new(),
        }
    }
}

static THREAD_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique (non-zero) ids for [`YsVM::call_func`] continuations.
static NEXT_CALL_CTX: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum YsThreadState {
    Running,
    Blocked,
    Parked,
}

// #[derive(Debug)]
pub struct YsThread {
    inner: UnsafeCell<YsThreadInner>,
}

unsafe impl Send for YsThread {}
unsafe impl Sync for YsThread {}

pub struct YsThreadInner {
    id: u64,
    vm: Arc<YsVM>,
    handle: Option<JoinHandle<()>>,
    cur_yr: Option<Arc<YsRoutine>>,
    state: YsThreadState,
    worker: bool, // true if it executes yr, false otherwise
}

impl YsThread {
    /// worker = true if it executes yrs
    pub fn new(vm: Arc<YsVM>, worker: bool) -> Self {
        Self {
            inner: UnsafeCell::new(YsThreadInner {
                handle: None,
                cur_yr: None,
                id: THREAD_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                vm,
                state: YsThreadState::Running,
                worker,
            }),
        }
    }

    fn get_ref(&self) -> &mut YsThreadInner {
        unsafe { &mut *self.inner.get() }
    }

    #[inline]
    pub fn id(&self) -> u64 {
        self.get_ref().id
    }

    #[inline]
    pub fn handle(&self) -> &mut Option<JoinHandle<()>> {
        &mut self.get_ref().handle
    }

    #[inline]
    pub fn cur_yr(&self) -> &Option<Arc<YsRoutine>> {
        &self.get_ref().cur_yr
    }

    #[inline]
    pub fn state(&self) -> YsThreadState {
        self.get_ref().state
    }

    #[inline]
    pub fn is_worker(&self) -> bool {
        self.get_ref().worker
    }
}

// #[derive(Debug)]
pub struct YsVM {
    pub heap: Heap,

    pub workers: RwLock<HashMap<u64, Arc<YsThread>>>,
    pub modules: RwLock<ModuleList>,

    // mutate only before any new threads are started
    pub mloaders: UnsafeCell<Vec<&'static dyn ModuleLoader>>,

    pub runq: RunQueue,
    pub ys_routines: Monitored<HashMap<u64, Arc<YsRoutine>>>,
    pub config: YsVMConfig,

    pub main_yr_id: AtomicU64,

    pub gc: GC,
}

pub struct GC {
    gc_requested: AtomicBool,
    gc_cond: Monitored<u32>,
    gc_done: Monitored<bool>,

    gc_needed: Monitored<bool>,
    rounds: AtomicU64,
    running_workers: AtomicU32,
}

impl GC {
    pub fn new() -> Self {
        Self {
            gc_requested: AtomicBool::new(false),
            gc_cond: Monitored::new(0),
            gc_done: Monitored::new(true),
            gc_needed: Monitored::new(false),
            rounds: AtomicU64::new(0),
            running_workers: AtomicU32::new(0),
        }
    }

    fn kick_gc(&self) {
        self.gc_needed.do_mut(|n| *n = true, Notify::One);
    }
}

unsafe impl Send for YsVM {}
unsafe impl Sync for YsVM {}

pub fn do_with_cur_thread<F, R>(f: F) -> R
where
    F: FnOnce(&mut YsThreadInner) -> R,
{
    let mut result: Option<R> = None;
    CUR_THREAD.with_borrow(|t| {
        let a = t.as_ref().unwrap();
        let r = unsafe { &mut *a.inner.get() };
        result = Some(f(r));
    });

    result.unwrap()
}

pub fn cur_thread_id() -> u64 {
    do_with_cur_thread(|t| t.id)
}

pub fn cur_yr() -> Option<Arc<YsRoutine>> {
    do_with_cur_thread(|t| t.cur_yr.clone())
}

pub fn cur_vm() -> Arc<YsVM> {
    do_with_cur_thread(|t| t.vm.clone())
}

pub fn set_cur_yr(yr: Option<Arc<YsRoutine>>) {
    do_with_cur_thread(|t| t.cur_yr = yr);
}

#[derive(Debug)]
pub struct RunQueue {
    q: Mutex<VecDeque<Arc<YsRoutine>>>,
    cond: Condvar,
    count: AtomicU64,
    waiters: AtomicU32,
}

impl RunQueue {
    pub fn new() -> RunQueue {
        RunQueue {
            q: Mutex::new(VecDeque::new()),
            cond: Condvar::new(),
            count: AtomicU64::new(0),
            waiters: AtomicU32::new(0),
        }
    }

    /// Pop the next runnable routine this caller may run. `ctx` is 0 for
    /// top-level workers; for a [`YsVM::call_func`] loop it is that call's
    /// continuation id, which is the only context allowed to resume routines
    /// suspended inside that call.
    pub fn next_yr_timeout(&self, d: Option<Duration>, ctx: u64) -> Option<Arc<YsRoutine>> {
        let ctid = cur_thread_id();
        let vm = cur_vm();
        let mut l: MutexGuard<'_, VecDeque<Arc<YsRoutine>>> = self.q.lock().unwrap();
        loop {
            l = vm.gc_check(
                |lock| {
                    drop(lock);
                },
                || self.q.lock().unwrap(),
                l,
            );
            let found: Option<usize> = l.iter().position(|r| {
                let st = r.state();
                let thread_ok = st.exec_thread_id < 0 || st.exec_thread_id as u64 == ctid;
                let ctx_ok = st.resume_ctx == 0 || st.resume_ctx == ctx;
                thread_ok && ctx_ok
            });
            if let Some(i) = found {
                let yr = l.remove(i).unwrap();
                self.count.fetch_sub(1, Relaxed);
                // println!("thread: {} picked yr: {}", ctid, yr.id);
                return Some(yr);
            } else if !l.is_empty() {
                // there are tasks in the queue, but they belong to other threads
                // or other call contexts, wake up one of them
                self.cond.notify_one();
            }

            let wr = vm.worker_wait(
                |lock| -> (MutexGuard<'_, VecDeque<Arc<YsRoutine>>>, bool) {
                    if let Some(to) = d {
                        let ret = self.cond.wait_timeout(lock, to).unwrap();
                        let r = ret.1;
                        (ret.0, r.timed_out())
                    } else {
                        (self.cond.wait(lock).unwrap(), false)
                    }
                },
                l,
            );

            if wr.1 {
                return None;
            }
            l = wr.0;
        }
    }

    pub fn next_yr(&self, ctx: u64) -> Arc<YsRoutine> {
        self.next_yr_timeout(None, ctx).unwrap()
    }

    pub fn enqueue(&self, r: Arc<YsRoutine>) {
        r.state().state = Runnable;
        let mut l = self.q.lock().unwrap();
        // println!("enqueueing yr: {}", r.id);
        l.push_back(r);
        self.count.fetch_add(1, Relaxed);
        let vm = cur_vm();
        if !vm.gc_requested() && self.waiters.load(Acquire) == 0 {
            // no one was waiting
            let more_worker = if let Ok(w) = vm.workers.try_read()
                && w.len()
                    < thread::available_parallelism()
                        .unwrap_or_else(|_| NonZero::new(2).unwrap())
                        .get()
            {
                true
            } else {
                false
            };
            if more_worker {
                cur_vm().new_worker();
            }
        }
        self.cond.notify_one();
    }
}

thread_local! {
    static CUR_THREAD: RefCell<Option<Arc<YsThread>>> = RefCell::new(None);

}

#[derive(Debug, Clone, Copy)]
pub struct YsVMConfig {
    pub debug: bool,
    pub sched_quota: u32,
    pub auto_gc: bool,
    pub gc_threshold: u32,
    pub interactive: Option<&'static dyn InteractiveModule>,
    pub debugger: Option<&'static dyn Debugger>,
    /// Redirect `print`/`println` here instead of stdout (used by `ys dap`).
    pub output_sink: Option<&'static dyn OutputSink>,
    /// Start the background event-poller thread. Benchmarks disable it so a
    /// fresh VM per iteration does not leak a polling thread.
    pub event_poller: bool,
}

impl YsVMConfig {
    pub fn new(debug: bool, auto_gc: bool) -> Self {
        Self {
            debug,
            sched_quota: 50,
            auto_gc,
            gc_threshold: 100,
            interactive: None,
            debugger: None,
            output_sink: None,
            event_poller: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepResult {
    Continue, // continue with next instruction
    Return,   // function return
    Yield,    // yield to other routines
}

type FrameResult = Value;

impl YsVM {
    pub fn new(config: YsVMConfig) -> Arc<YsVM> {
        let vm = Arc::new(YsVM {
            heap: Heap::new(&config),
            modules: RwLock::new(ModuleList::new()),
            mloaders: UnsafeCell::new(Vec::new()),
            workers: RwLock::new(HashMap::new()),
            runq: RunQueue::new(),
            ys_routines: Monitored::new(HashMap::new()),
            config,
            main_yr_id: AtomicU64::new(0),
            gc: GC::new(),
        });
        vm
    }

    pub fn get_module_loaders(&self) -> &'static Vec<&'static dyn ModuleLoader> {
        unsafe { &*self.mloaders.get() }
    }

    pub fn new_yr(
        self: &Arc<Self>,
        callable: Value,
        args: Vec<Value>,
        add_to_runq: bool,
    ) -> YsResult<Arc<YsRoutine>> {
        // check
        let c = do_on_err(
            || callable.get_callable(),
            || {
                callable.put();
                args.iter().for_each(|v| {
                    v.put();
                });
            },
        )?;

        let mut r = Arc::new(YsRoutine::new(
            callable.get(),
            args.clone().iter().map(|v| v.get()).collect(),
        ));

        // id is the address
        let id = r.as_ref() as *const YsRoutine as u64;
        Arc::get_mut(&mut r).unwrap().id = id;
        match c {
            Callable::Closure(c) => {
                let closure = c.get_closure().unwrap();
                let cyr = cur_yr();
                for u in &closure.upvalues {
                    let uv = u.get_upvalue().unwrap();
                    uv.close_on_call_stack(&mut cyr.as_ref().unwrap().state().call_stack);
                }
            }
            _ => {}
        };

        r.get(); // the running yr owns itself

        // newly create, fine without locking
        r.state()
            .call_stack
            .frames
            .push(CallFrame::new(self, callable, args, 0)?);
        self.ys_routines.do_mut(
            |yl| {
                yl.insert(id, r.clone());
            },
            Notify::One,
        );

        if add_to_runq {
            self.runq.enqueue(r.clone());
        }

        Ok(r.clone())
    }

    fn exec_module_init(
        self: &Arc<Self>,
        module: &Module,
        module_idx: usize,
    ) -> YsResult<Option<Value>> {
        let mut ret_value: Option<Value> = None;
        if module.ex_module.is_none() {
            let f = module.load_function("__init__@0").ok_or_else(|| {
                runtime_error!("Module init function not found: {}", &module.name)
            })?;
            let r = self.call_func(
                Value::callable(Callable::Func(Func {
                    module_idx: module_idx as u32,
                    func_idx: f.0 as u32,
                }))?,
                Vec::new(),
            )?;
            match r {
                CallResult::Return(ret) => {
                    ret_value = ret;
                }
                _ => {
                    unreachable!();
                }
            }
        } else {
            let lm = self.get_module(module_idx)?;
            module
                .functions
                .iter()
                .filter(|f| f.num_upvalues == 0)
                .enumerate()
                .for_each(|f| {
                    let func = Value::func(Func {
                        module_idx: module_idx as u32,
                        func_idx: f.0 as u32,
                    });
                    lm.add_export(f.1.name.clone(), func);
                });
        }
        module.init_done();
        Ok(ret_value)
    }

    fn init_add_module(
        self: &Arc<Self>,
        m: &'static Module,
        path: Option<&str>,
    ) -> YsResult<(LoadedModule, usize, Option<Value>)> {
        let idx: usize;
        {
            let mut lock = self.modules.write().unwrap();
            let list = &mut *lock;
            if let Some(m) = list.module_refs.get(&m.name) {
                return Ok((list.modules[*m], *m, None));
            }
            idx = list.modules.len();
            list.modules.push(LoadedModule::new(m)); // add it, not initialized yet
            list.module_refs.insert(m.name.clone(), idx);
            if let Some(p) = path {
                list.path_refs.insert(p.to_string(), idx);
            }
        }

        let ret_value = self.exec_module_init(m, idx)?;

        let lock = self.modules.read().unwrap();
        let list = &*lock;
        return Ok((list.modules[idx], idx, ret_value));
    }

    fn do_for_each_loader<P>(
        self: &Arc<Self>,
        p: P,
        f: impl Fn(&dyn ModuleLoader, P) -> YsResult<Module>,
    ) -> YsResult<&'static Module>
    where
        P: Copy,
    {
        let mut err: Option<YsError> = None;

        for m in self.get_module_loaders() {
            let mo = f(*m, p);
            if let Ok(rm) = mo {
                let b = Box::new(rm);
                return Ok(Box::leak(b));
            } else if err.is_none() {
                err = mo.err();
            }
        }
        if let Some(e) = err {
            return Err(e);
        } else {
            return Err(vm_error!("No module loader"));
        }
    }

    fn load_module_from_path(self: &Arc<Self>, path: &str) -> YsResult<&'static Module> {
        let m = self.do_for_each_loader(path, |l, p| l.resolve_load(p))?;
        Ok(m)
    }

    fn load_module_from_bc(self: &Arc<Self>, bc: &[u8]) -> YsResult<&'static Module> {
        let m = self.do_for_each_loader(bc, |l, b| {
            let mut r: &[u8] = b;
            l.load_module(&mut r)
        })?;
        Ok(m)
    }

    pub fn load_module(
        self: &Arc<Self>,
        path: &str,
    ) -> YsResult<(LoadedModule, usize, Option<Value>)> {
        {
            let lock = self.modules.read().unwrap();
            let list = &*lock;
            if let Some(i) = list.path_refs.get(path) {
                let mp = &list.modules[*i];
                return Ok((*mp, *i, None));
            }
        }

        let m = self.load_module_from_path(path)?;
        self.init_add_module(m, Some(path))
    }

    pub fn load_module_bc(
        self: &Arc<Self>,
        bc: &[u8],
    ) -> YsResult<(LoadedModule, usize, Option<Value>)> {
        let m = self.load_module_from_bc(bc)?;
        self.init_add_module(m, None)
    }

    pub fn register_mloader(&self, mloader: &'static dyn ModuleLoader) {
        let reg = unsafe { &mut *self.mloaders.get() };
        reg.push(mloader);
    }

    fn register_std(&self) {
        self.register_mloader(&YS_MLOADER);
        self.register_mloader(&NATIVE_MODULE_LOADER);
    }

    #[inline]
    pub fn gc_requested(self: &Arc<Self>) -> bool {
        self.gc.gc_requested.load(SeqCst)
    }

    #[inline]
    pub fn gc_rounds(self: &Arc<Self>) -> u64 {
        self.gc.rounds.load(Relaxed)
    }

    #[inline]
    pub fn kick_gc(self: &Arc<Self>) {
        self.gc.kick_gc();
    }

    /// if gc was requested, then calls b(l) and wait until gc is done, and then return a(), otherwise return l directly
    fn gc_check<B, A, L>(self: &Arc<Self>, b: B, a: A, l: L) -> L
    where
        B: Fn(L),
        A: Fn() -> L,
    {
        let mut r = l;
        while self.gc_requested() {
            b(r);
            do_with_cur_thread(|t| {
                t.state = Parked;
            });

            self.workers_stopped();

            // notify gc
            self.gc.gc_cond.do_mut(|_| {}, Notify::One);

            // wait until gc is done
            self.gc.gc_done.wait_until(|c| *c);

            do_with_cur_thread(|t| {
                t.state = Running;
            });
            self.workers_resume();
            r = a();
        }

        r
    }

    fn worker_wait<F, A, R>(self: &Arc<Self>, wait_fn: F, a: A) -> R
    where
        F: FnOnce(A) -> R,
    {
        self.runq.waiters.fetch_add(1, Acquire);
        // entering blocked state
        self.enter_blocked();

        let r = wait_fn(a);

        self.leave_blocked();
        self.runq.waiters.fetch_sub(1, Release);
        r
    }

    /// current thread is about to be blocked, i.e waiting for something to wake it up
    fn enter_blocked(self: &Arc<Self>) {
        do_with_cur_thread(|t| {
            t.state = YsThreadState::Blocked;
        });
        self.workers_stopped();
        if self.gc_requested() {
            self.gc.gc_cond.notify(Notify::One);
        }
    }

    /// current thread is leaving blocked state, i.e become running again
    fn leave_blocked(self: &Arc<Self>) {
        do_with_cur_thread(|t| {
            t.state = YsThreadState::Running;
        });
        self.workers_resume();
    }

    #[inline]
    fn workers_resume(self: &Arc<Self>) {
        self.gc.running_workers.fetch_add(1, Relaxed);
    }

    #[inline]
    fn workers_stopped(self: &Arc<Self>) {
        self.gc.running_workers.fetch_sub(1, Relaxed);
    }

    pub fn gc(self: &Arc<Self>) {
        // stop the world
        let is_worker = do_with_cur_thread(|t| t.worker);
        self.gc.gc_done.do_mut(|d| *d = false, Notify::None);
        // set flag, no new worker will be created until gc is done
        self.gc.gc_requested.store(true, SeqCst);
        let rw: u32 = if is_worker { 1 } else { 0 };

        // wait until all other workers are stopped
        self.gc
            .gc_cond
            .wait_until(|_| self.gc.running_workers.load(Relaxed) == rw);

        // scan & mark & swipe
        self.ys_routines.do_read(|m| {
            m.iter().for_each(|(_, r)| gc::scan_yr(r));
        });
        gc::swipe(&self.heap);

        self.gc.rounds.fetch_add(1, Relaxed);

        self.gc.gc_requested.store(false, Release);
        // resume
        self.gc.gc_done.do_mut(
            |d| {
                *d = true;
            },
            Notify::All,
        );
    }

    fn gc_thread(self: &Arc<Self>) {
        self.new_thread(
            || {
                let vm = cur_vm();
                loop {
                    // println!("gc thread: waiting");
                    vm.gc.gc_needed.wait_until(|n| *n);
                    // println!("g cthread: starting");
                    vm.gc();
                    // println!("gc thread: done");
                    vm.gc.gc_needed.do_mut(|n| *n = false, Notify::None);
                }
            },
            false,
        );
    }

    /// first thing to do when a vm starts running
    fn init(self: &Arc<Self>) {
        // special handling for main thread which is also a worker
        let th = YsThread::new(self.clone(), true);
        // count myself in
        self.gc.running_workers.fetch_add(1, Relaxed);
        let t = Arc::new(th);
        // thread local ref
        CUR_THREAD.set(Some(t.clone()));
        {
            let mut l = self.workers.write().unwrap();
            l.insert(t.id(), t);
        }
        if self.config.event_poller {
            start_event_poller(|f| {
                self.new_thread(f, false);
            });
        }
        self.register_std();

        native::register_native_modules(|m| {
            builtin::Builtin::register(m);
            file::Fs::register(m);
            os::OS::register(m);
            net::Net::register(m);
            net::Tcp::register(m);
            net::Udp::register(m);
            sync::Sync::register(m);
            json::Json::register(m);
            time::Time::register(m);
            // TODO: register other native modules
        });
        if self.config.auto_gc {
            self.gc_thread();
        }
    }

    fn handle_mod_err(self: &Arc<Self>, e: YsError) {
        let msg = format!(
            "{}: {}. trace:\n{}",
            e.kind,
            e.message.as_deref().unwrap_or(""),
            e.stack_trace.format()
        );
        match self.config.output_sink {
            Some(sink) => sink.write_stderr(&format!("{msg}\n")),
            None => eprintln!("{msg}"),
        }
    }

    /// Find & load the module from mod_path and run
    pub fn run(self: Arc<Self>, mod_path: &str) -> u8 {
        self.init();
        // load executes the module
        let r = self.load_module(mod_path);
        self.handle_main_mod_result(r)
    }

    fn handle_main_mod_result(
        self: &Arc<Self>,
        r: YsResult<(LoadedModule, usize, Option<Value>)>,
    ) -> u8 {
        let m = if let Err(e) = r {
            self.handle_mod_err(e);
            return 1;
        } else {
            r.unwrap()
        };
        // the main thread is also a woker thread
        loop {
            let all_stopped = self
                .ys_routines
                .do_read(|rs| rs.values().all(|r| r.state().state == Stopped));
            if all_stopped {
                break;
            }
            let ret = self.runq.next_yr_timeout(Some(Duration::from_millis(10)), 0);
            if let Some(y) = ret {
                _ = self.run_yr(y);
            }
        }
        self.return_value(m.2)
    }

    pub fn run_module(self: Arc<Self>, module: &'static Module) -> u8 {
        self.init();
        let r = self.init_add_module(module, None);
        self.handle_main_mod_result(r)
    }

    fn return_value(&self, ret: Option<Value>) -> u8 {
        if let Some(v) = ret {
            if v.is_int() {
                return v.get_int().unwrap() as u8;
            } else {
                return 0;
            }
        } else {
            return 0;
        }
    }

    /// Run from byte code, printing (and swallowing) any error. Returns 1 on error.
    pub fn run_bc(self: Arc<Self>, bc: &[u8]) -> u8 {
        match self.clone().try_run_bc(bc) {
            Ok(code) => code,
            Err(e) => {
                self.handle_mod_err(e);
                1
            }
        }
    }

    /// Run from byte code and return the module's exit value, or the first error
    /// raised while loading/initializing it.
    ///
    /// Unlike [`run_bc`](Self::run_bc) this does not print or swallow the error,
    /// which makes it suitable for callers that need to react to failures (tests,
    /// tooling). Spawned Y routines are awaited until they stop.
    pub fn try_run_bc(self: Arc<Self>, bc: &[u8]) -> YsResult<u8> {
        self.init();
        let (_, _, ret) = self.load_module_bc(bc)?;
        self.wait_for_routines();
        Ok(self.return_value(ret))
    }

    /// Block until every spawned Y routine has stopped. Returns immediately when
    /// no Y routine was ever spawned.
    fn wait_for_routines(&self) {
        self.ys_routines
            .wait_until(|rs| rs.values().all(|r| r.state().state == Stopped));
    }

    fn new_thread<F>(self: &Arc<Self>, f: F, worker: bool) -> Arc<YsThread>
    where
        F: FnOnce() -> () + Send + 'static,
    {
        let t = Arc::new(YsThread::new(self.clone(), worker));
        {
            let t2 = t.clone();
            // let mut locked = t.lock().unwrap();
            let th = t.handle();
            let jh = thread::spawn(move || {
                CUR_THREAD.set(Some(t2.clone()));
                {
                    // wait until the parent returns to continue so that
                    // YsThread is fully initialized (by the parent) when any of the code
                    // run in this thread gets to see it
                    // let _wait = t2.lock().unwrap();
                }
                f();
            });
            th.replace(jh);
        }
        t
    }

    pub fn new_worker(self: &Arc<Self>) {
        let t = self.new_thread(
            || {
                let v = cur_vm();
                do_with_cur_thread(|t| t.worker = true);
                v.gc.running_workers.fetch_add(1, Relaxed); // one running worker
                loop {
                    let y = v.next_runnable(0);
                    _ = v.run_yr(y);
                }
            },
            true,
        );
        let mut l = self.workers.write().unwrap();
        l.insert(t.id(), t.clone());
    }

    pub fn call_func(self: &Arc<Self>, callable: Value, args: Vec<Value>) -> YsResult<CallResult> {
        let Some(cr) = cur_yr() else {
            return self.call_func_yr(callable, args);
        };

        let cs = &mut cr.state().call_stack;
        let bp = cr.state().stack.len();
        let fi = cs.len();
        let f = CallFrame::new(self, callable, args, bp)?;
        cs.frames.push(f);

        // A routine suspended inside this call can only be resumed here, where
        // the return frame (`fi`) is known. Tag it so other scheduler loops
        // leave it in the run queue instead of running it without `return_at`.
        let ctx = NEXT_CALL_CTX.fetch_add(1, Relaxed) + 1;
        let prev_ctx = cr.state().resume_ctx;
        cr.state().resume_ctx = ctx;

        let restore_ctx = || cr.state().resume_ctx = prev_ctx;
        let cr_id = cr.id;
        // The lock is held by the `run_yr` that entered this routine; once we
        // park in `next_runnable` we have to take it again when we resume.
        let mut needs_lock = false;
        loop {
            let current = if needs_lock {
                self.next_runnable(ctx)
            } else {
                cr.clone()
            };
            if current.id != cr_id {
                // The queue handed us another routine. Give it a proper turn of
                // its own: `run_yr` switches `cur_yr` and takes its lock. Running
                // it with our `cur_yr`/lock would make its `sleep`, nested
                // `call_func`, etc. operate on `cr`'s call stack instead.
                let _ = self.run_yr(current);
                continue;
            }
            if needs_lock {
                current.lock_and_hold();
            }
            match self.run_yr0(current, Some(fi)) {
                Err(e) => {
                    restore_ctx();
                    return Err(e);
                }
                Ok(Some(r)) => {
                    restore_ctx();
                    return Ok(CallResult::Return(Some(r)));
                }
                Ok(None) => {
                    if cr.state().state == Stopped {
                        restore_ctx();
                        return Ok(CallResult::Return(None));
                    }
                }
            }
            needs_lock = true;
        }
    }

    fn call_func_yr(self: &Arc<Self>, callable: Value, args: Vec<Value>) -> YsResult<CallResult> {
        let mut yr = self.new_yr(callable, args, false)?;
        let id = yr.id;

        // first yr is the main yr
        if self.main_yr_id.load(Relaxed) == 0 {
            self.main_yr_id.store(id, Relaxed);
        }

        {
            let _lock = yr.lock();
            yr.state().exec_thread_id = cur_thread_id() as i64; // bind to current thread id
        }

        loop {
            let is_this = yr.id == id;
            self.run_yr(yr.clone())?;
            if is_this {
                // no lock on yr here
                let s = yr.state();
                if s.state == Stopped {
                    let ret;
                    if let Some(ref e) = s.error {
                        ret = Err(e.clone());
                    } else {
                        ret = Ok(CallResult::Return(s.ret_value.map(|v| v.get())));
                    }
                    self.remove_yr(yr.id);
                    return ret;
                }
            }
            yr = self.next_runnable(0);
        }
    }

    pub fn remove_yr(&self, id: u64) {
        // eprintln!("removing yr: {}", id);
        self.ys_routines.do_mut(|m| m.remove(&id), Notify::All);
    }

    fn exit_yr(&self, r: &Arc<YsRoutine>, s: &mut YrExecState, error: Option<YsError>) {
        if let Some(e) = error {
            s.error = Some(e);
        } else {
            if !s.stack.is_empty() {
                s.ret_value = Some(s.stack.pop().unwrap());
                while !s.stack.is_empty() {
                    s.stack.pop().unwrap().put();
                }
            }
        }
        s.state = Stopped;
        r.exit();
        self.ys_routines.do_mut(
            |_| {
                // yl.remove(&r.id); // don't remove it yet as others might be waiting on it
            },
            Notify::All,
        );
        // release the ref
        Value::yr(r.id).put();
    }

    /// Wait for the next routine this caller may run (see [`RunQueue::next_yr_timeout`]).
    fn next_runnable(self: &Arc<Self>, ctx: u64) -> Arc<YsRoutine> {
        // unlock the current yr as runq.next_yr could block
        let cyr = cur_yr();
        if let Some(r) = cyr.as_ref() {
            r.unlock();
        }
        self.runq.next_yr(ctx)
    }

    pub fn enqueue(self: &Arc<Self>, yr: Arc<YsRoutine>) {
        yr.unlock();
        self.runq.enqueue(yr);
    }

    /// advances the ys routine until either it returns/yields or it's time to reschedule
    /// yr was already locked
    pub fn run_yr(self: &Arc<Self>, yr: Arc<YsRoutine>) -> YsResult<()> {
        do_with_cur_yr_unlocked(|| {
            // save current yr (if any)
            let cyr = cur_yr();

            let r = yr.clone();
            set_cur_yr(Some(yr.clone()));

            // lock
            r.lock_and_hold();

            let ret = self.run_yr0(yr, None);

            // unlock
            r.unlock();

            // restore previous yr
            set_cur_yr(cyr);

            if let Err(e) = ret { Err(e) } else { Ok(()) }
        })
    }

    fn handle_interactive(
        self: &Arc<Self>,
        yr: &Arc<YsRoutine>,
        cs: &mut CallStack,
        stack: &mut Stack,
        error: Option<YsError>,
    ) -> bool {
        if yr.id == self.main_yr_id.load(Relaxed)
            && cs.len() == 1
            && self.config.interactive.is_some()
        {
            let mut rh = Value::null();
            let ret = if let Some(e) = error {
                Err(e)
            } else {
                let r = if stack.is_empty() {
                    Value::null()
                } else {
                    stack.pop().unwrap()
                };
                rh = r;
                Ok(r)
            };
            stack.clear();
            let im = self.config.interactive.unwrap();
            let nfidx = im.next(ret);

            rh.put(); // release

            if let Some(fi) = nfidx {
                // resume: reset ip, module & function
                let frame = cs.frames.last_mut().unwrap();
                match &mut frame.frame {
                    Frame::YsCallFrame(f) => {
                        f.ip = 0;
                        f.func_index = fi;
                        f.func = f.module.get_function(f.func_index).unwrap();
                    }
                    _ => unreachable!(),
                }
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    // advances the ys routine until either it returns/yields or it's time to reschedule
    fn run_yr0(
        self: &Arc<Self>,
        yr: Arc<YsRoutine>,
        return_at: Option<usize>,
    ) -> YsResult<Option<FrameResult>> {
        let r = yr.state();

        r.state = YrState::Running;
        let mut steps: u32 = 0;
        loop {
            {
                if self.gc.gc_requested.load(Relaxed) {
                    // put it back into the runq, resume after gc completes
                    self.enqueue(yr.clone());
                    return Ok(None);
                }
                if let Some(d) = self.config.debugger
                    && matches!(
                        r.call_stack.get_current_frame(),
                        Some(cf) if matches!(cf.frame, Frame::YsCallFrame(_))
                    )
                {
                    d.before_instruction(DebugContext {
                        vm: self,
                        yr: &yr,
                        call_stack: &mut r.call_stack,
                        stack: &mut r.stack,
                    });
                }
                let ret = self.step(&mut r.stack, &mut r.call_stack);
                steps += 1;

                if let Ok(b) = ret {
                    match b {
                        StepResult::Return => {
                            if self.handle_interactive(&yr, &mut r.call_stack, &mut r.stack, None) {
                                continue;
                            }

                            let return_now = if let Some(f) = &return_at
                                && *f == r.call_stack.get_current_frame_index().unwrap()
                            {
                                let frame = &r.call_stack.frames[*f];
                                assert!(r.stack.len() == frame.stack_bp + 1); // function must return a value
                                Some(r.stack.pop().unwrap())
                            } else {
                                None
                            };
                            self.pop_frame(&mut r.call_stack, &mut r.stack, true);
                            if r.call_stack.frames.is_empty() {
                                self.exit_yr(&yr, r, None);
                                return Ok(None); // routine completed
                            }
                            if let Some(r) = return_now {
                                return Ok(Some(r));
                            }
                        }
                        StepResult::Yield => {
                            // volentarily yielding, step() handles the wait state/requeue, just return here
                            return Ok(None); // yield to next routine
                        }
                        _ => {}
                    }
                } else if let Err(e) = ret {
                    let eh = self.handle_exception(
                        &mut r.call_stack,
                        &mut r.stack,
                        e.clone(),
                        return_at,
                    );
                    if let Ok(ret) = eh {
                        if !ret {
                            if self.handle_interactive(
                                &yr,
                                &mut r.call_stack,
                                &mut r.stack,
                                Some(e.clone()),
                            ) {
                                continue;
                            }
                            self.exit_yr(&yr, r, Some(e.clone()));
                            return Err(e);
                        }
                    } else {
                        return Err(eh.unwrap_err()); // func call error
                    }
                }
                if steps >= self.config.sched_quota && self.runq.count.load(Relaxed) > 0 {
                    self.enqueue(yr.clone());
                    return Ok(None); // yield to next routine
                }
            }
        }
    }

    fn cleanup_stack(stack: &mut Stack, pos: usize) {
        for i in pos..stack.len() {
            let v = &mut stack.data[i];
            v.put();
            *v = Value::null();
        }
    }

    fn cleanup_pending_finally(f: &mut YsCallFrame, handler_ip: u32) {
        if f.pending_finally.is_empty() {
            return;
        }
        while !f.pending_finally.is_empty() {
            let last = f.pending_finally.last().unwrap();
            if handler_ip >= last.end_ip {
                // handler outside the finally block, rendering pending finally stale
                f.pending_finally.pop();
            }
        }
    }

    fn get_ex_entry<'a>(&self, func: &'a Function, ip: u32) -> Option<&'a ExceptionEntry> {
        // Find the innermost matching entry (highest depth)
        let entry = func
            .exception_table
            .entries
            .iter()
            .filter(|e| ip >= e.start_ip && ip <= e.end_ip)
            .max_by_key(|e| e.depth);
        entry
    }

    fn get_ex_entry_by_finally_ip<'a>(
        &self,
        func: &'a Function,
        fip: u32,
    ) -> Option<&'a ExceptionEntry> {
        // Find the innermost matching entry (highest depth)
        let entry = func
            .exception_table
            .entries
            .iter()
            .filter(|e| e.finally_ip.is_some() && e.finally_ip.unwrap().0 == fip)
            .max_by_key(|e| e.depth);
        entry
    }

    fn handle_exception(
        &self,
        call_stack: &mut CallStack,
        stack: &mut Stack,
        error: YsError,
        return_at: Option<usize>,
    ) -> YsResult<bool> {
        call_stack.pending_rethrow = None;
        call_stack.current_exception = Some(error.clone());

        while let Some(frame) = call_stack.frames.last_mut() {
            // reset stack to the base pointer: each statement must leave the stack clean/empty with respect to the frame base pointer
            Self::cleanup_stack(stack, frame.stack_bp);
            match &mut frame.frame {
                Frame::NativeMethodFrame(_) => {}
                Frame::YsCallFrame(f) => {
                    // Find the innermost matching entry (highest depth)
                    let entry = self.get_ex_entry(f.func, f.ip as u32);

                    if let Some(entry) = entry {
                        if let Some(catch_ip) = entry.catch_ip {
                            Self::cleanup_pending_finally(f, catch_ip);
                            // Catch handles the exception; finally (if any) runs via
                            // the normal-path jump after the catch body.
                            f.ip = catch_ip as usize;
                            stack.push(Value::error(error));
                            return Ok(true);
                        }
                        if let Some(finally_ip) = entry.finally_ip {
                            Self::cleanup_pending_finally(f, finally_ip.0);
                            f.pending_finally.push(PendingFinally {
                                start_ip: finally_ip.0,
                                end_ip: finally_ip.1,
                                resume_ip: finally_ip.1,
                            });
                            // Run finally body with pending rethrow so EXIT_FINALLY
                            // propagates the exception afterward.
                            call_stack.pending_rethrow = Some(error);
                            f.ip = finally_ip.0 as usize;
                            return Ok(true);
                        }
                        // Entry with neither catch nor finally — skip (shouldn't exist)
                    }
                }
            }

            // Pop frame if not caught here
            if call_stack.len() > 1 {
                let return_now = if let Some(f) = &return_at
                    && *f == call_stack.get_current_frame_index().unwrap()
                {
                    true
                } else {
                    false
                };
                self.pop_frame(call_stack, stack, false);
                if return_now {
                    return Err(error);
                }
            } else {
                break;
            }
        }

        Ok(false)
    }

    pub fn get_module(&self, idx: usize) -> YsResult<LoadedModule> {
        let mlist = &*self.modules.read().unwrap();
        let m = *mlist.modules.get(idx).ok_or_else(|| {
            YsError::with_kind_message(VMError, format!("Module not found, idx: {}", idx))
        })?;
        Ok(m)
    }

    fn pop_frame(&self, call_stack: &mut CallStack, stack: &mut Stack, fn_return: bool) {
        let frame = call_stack.frames.last_mut().unwrap();
        // keep the return value in case of normal return, which is at bp + 1, for the calling frame
        let start = if fn_return {
            frame.stack_bp + 1
        } else {
            frame.stack_bp
        };
        for _ in start..stack.len() {
            let r = &mut stack.pop().unwrap();
            r.put();
        }
        frame.done();

        // pop the frame at the end
        call_stack.frames.pop();
    }

    fn fetch_next_u32(frame: &mut YsCallFrame, func: &Function) -> YsResult<u32> {
        if frame.ip + 4 > func.instructions.len() {
            return Err(YsError::with_kind_message(
                VMError,
                "Unexpected EOF reading u32 operand".to_string(),
            ));
        }
        let bytes = &func.instructions[frame.ip..frame.ip + 4];
        frame.ip += 4;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    /// pop the value from the stack, call A on it, put() the value in case A returns error
    #[inline]
    fn pop_value<R, A>(stack: &mut Stack, a: A) -> YsResult<R>
    where
        A: Fn(Value) -> YsResult<R>,
    {
        let v = stack.pop()?;
        do_on_err(
            || a(v),
            || {
                v.put();
            },
        )
    }

    /// one step, one YS instruction, or a native function call.
    fn step(
        self: &Arc<Self>,
        stack: &mut Stack,
        call_stack: &mut CallStack,
    ) -> YsResult<StepResult> {
        let frame_idx = call_stack.get_current_frame_index().unwrap();
        let call_frame = call_stack.frames.last_mut().unwrap();
        let frame: &mut YsCallFrame;

        let rh = |cs: &mut CallStack, s: &mut Stack, r: CallResult| -> YsResult<StepResult> {
            match r {
                CallResult::Return(val) => {
                    s.push(val.unwrap_or(Value::null()));
                    return Ok(StepResult::Return);
                }
                CallResult::Yield => {
                    // function call returned but this yr is probably waiting on something else, so it's put to sleep
                    // and will be woken up later to continue with next instruciton,
                    // difference to Restart: Restart indicates the function has to be called again next time it's ready
                    // Yield indicates it should continue with next instruction instead of re-executing this function
                    s.push(Value::null());
                    self.pop_frame(cs, s, true);
                    return Ok(StepResult::Yield);
                }
                CallResult::Restart => {
                    // frame stays the same as it has to be restarted next time
                    return Ok(StepResult::Yield);
                }
            }
        };
        match &mut call_frame.frame {
            Frame::NativeMethodFrame(f) => {
                let args: &[Value] = &call_frame
                    .local_variables
                    .iter()
                    .map(|e| e.0)
                    .collect::<Vec<Value>>();
                let r = (f.method)(f.this, args)?;
                return rh(call_stack, stack, r);
            }
            Frame::YsCallFrame(f) => {
                frame = f;
            }
        }

        let module_idx = frame.module_idx;
        let module = frame.module;
        let func = frame.func;

        if let Some(m) = module.ex_module {
            // not YS code
            let mut args = Vec::new();
            args.extend(call_frame.local_variables.iter().map(|(v, _)| *v));
            let r = m.interpreter.call(self.clone(), module, func, &args)?;
            return rh(call_stack, stack, r);
        }

        if frame.ip >= func.instructions.len() {
            // shouldn't happen for a properly compiled function
            return Ok(StepResult::Return);
        }

        let this_ip = frame.ip; // save this
        let opcode_byte = func.instructions[frame.ip];
        frame.ip += 1;
        let opcode = OpCode::try_from(opcode_byte).unwrap_or_else(|_| OpCode::NOP);

        if self.config.debug {
            println!(
                "[VM DEBUG] Fn={} IP={:<4} Op={:?}, code: {}",
                func.name,
                frame.ip - 1,
                opcode,
                opcode_byte
            );
        }

        match opcode {
            OpCode::NOP => {}
            OpCode::HALT => {
                // XXX: handle exit
                let _code = if frame.ip < func.instructions.len() {
                    let c = func.instructions[frame.ip];
                    frame.ip += 1;
                    c as i64
                } else {
                    0
                };
                // return Step
            }
            OpCode::CONST => {
                let const_idx = Self::fetch_next_u32(frame, func)? as usize;
                let constant = module
                    .get_constant(const_idx)
                    .ok_or_else(|| vm_error!("Invalid constant index {}", const_idx))?;
                match constant {
                    Constant::Null => stack.push(Value::null()),
                    Constant::Integer(i) => stack.push(Value::int(*i)),
                    Constant::Float(f) => stack.push(Value::float(*f)),
                    Constant::Bool(b) => stack.push(Value::bool(*b)),
                    Constant::String(s) => {
                        let v = Value::string(s.clone());
                        stack.push(v);
                    }
                    Constant::Function(fn_idx) => {
                        let fv = Value::func(Func {
                            module_idx: module_idx as u32,
                            func_idx: *fn_idx as u32,
                        });
                        stack.push(fv);
                    }
                }
            }

            OpCode::CONST_0
            | OpCode::CONST_1
            | OpCode::CONST_2
            | OpCode::CONST_3
            | OpCode::CONST_4
            | OpCode::CONST_5
            | OpCode::CONST_6
            | OpCode::CONST_7
            | OpCode::CONST_8
            | OpCode::CONST_9 => {
                stack.push(Value::int(opcode as i64 - OpCode::CONST_0 as i64));
            }
            OpCode::CONST_TRUE => {
                stack.push(Value::bool(true));
            }
            OpCode::CONST_FALSE => {
                stack.push(Value::bool(false));
            }
            OpCode::CONST_NULL => {
                stack.push(Value::null());
            }
            OpCode::CONST_CHAR => {
                let c = Self::fetch_next_u32(frame, func)?;
                stack.push(Value::char(
                    char::from_u32(c).ok_or(vm_error!("Invalid char: {}", c))?,
                ));
            }
            OpCode::LOAD => {
                let idx = Self::fetch_next_u32(frame, func)? as usize;
                if idx >= call_frame.local_variables.len() {
                    return Err(vm_error!("Local variable index {} out of bounds", idx));
                }
                stack.push(call_frame.local_variables[idx].0.get());
            }
            OpCode::STORE => {
                let idx = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                if idx >= call_frame.local_variables.len() {
                    call_frame
                        .local_variables
                        .resize(idx + 1, (Value::null(), Value::null()));
                }
                let old = call_frame.local_variables[idx].0;
                call_frame.local_variables[idx].0 = val;
                old.put();
            }
            OpCode::POP => {
                let v = stack.pop()?;
                v.put();
            }
            OpCode::DUP => {
                let val = stack.peek()?;
                stack.push(val.get());
            }
            OpCode::ADD
            | OpCode::SUB
            | OpCode::MUL
            | OpCode::DIV
            | OpCode::MOD
            | OpCode::EQ
            | OpCode::LT => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                let release_ref = || {
                    a.put();
                    b.put();
                };
                let t = a.get_obj_type()?;
                let ret;
                if opcode == OpCode::EQ {
                    let eqf = t.operators.eq;
                    let eq = |this: Value, args: &[Value]| -> YsResult<CallResult> {
                        if let Some(f) = eqf {
                            let ret = f(this, args);
                            if ret.is_ok() {
                                return ret;
                            }
                        }
                        Ok(CallResult::Return(Some(Value::bool(this == args[0]))))
                    };
                    ret = eq(a, std::slice::from_ref(&b)).unwrap();
                } else {
                    let op = match opcode {
                        OpCode::ADD => t.operators.add,
                        OpCode::SUB => t.operators.sub,
                        OpCode::MUL => t.operators.mul,
                        OpCode::DIV => t.operators.div,
                        OpCode::MOD => t.operators.rem,
                        OpCode::LT => t.operators.lt,
                        _ => unreachable!(),
                    };

                    let string_join = || -> YsResult<CallResult> {
                        if opcode == OpCode::ADD && (a.is_str_compitible() || b.is_str_compitible())
                        {
                            // try string join
                            let s1;
                            let s2;
                            if a.is_str_compitible() {
                                s1 = a.get_str()?.to_string();
                                s2 = b.get_obj_type().unwrap().obj_to_string(b)?;
                            } else {
                                s1 = a.get_obj_type().unwrap().obj_to_string(a)?;
                                s2 = b.get_str().unwrap().to_string();
                            }
                            let s = s1 + s2.as_str();
                            Ok(CallResult::Return(Some(Value::string(s))))
                        } else {
                            Err(argument_error!("Invalid op"))
                        }
                    };

                    if let Some(f) = op {
                        let r = f(a, std::slice::from_ref(&b));
                        if let Ok(s) = r {
                            ret = s;
                        } else {
                            let e = r.unwrap_err();
                            ret = string_join().map_err(|_| {
                                release_ref();
                                e
                            })?;
                        }
                    } else {
                        // try string join
                        ret = string_join().map_err(|_| {
                            release_ref();
                            type_error!("Invalid types for {}: {} and {}", opcode.to_string(), a, b)
                        })?;
                    }
                }

                if let CallResult::Return(Some(r)) = ret {
                    stack.push(r);
                } else {
                    stack.push(Value::null());
                }
                // continue path
                release_ref();
            }

            OpCode::JMP => {
                let addr = Self::fetch_next_u32(frame, func)? as usize;
                frame.ip = addr;
            }
            OpCode::JZ => {
                let addr = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                let is_zero = if val.is_bool() {
                    !val.get_bool().unwrap()
                } else if val.is_null() {
                    true
                } else if val.is_int() {
                    val.get_int().unwrap() == 0
                } else if val.is_float() {
                    val.get_float().unwrap() == 0.
                } else {
                    false
                };
                if is_zero {
                    frame.ip = addr;
                }
                val.put();
            }
            OpCode::CALL | OpCode::YR => {
                let is_yr = opcode == OpCode::YR;
                let callable = stack.pop()?;
                let num_args = Self::fetch_next_u32(frame, func)? as usize;
                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push(stack.pop()?);
                }
                args.reverse();
                if is_yr {
                    // start another Y routine
                    let r = self.new_yr(callable, args, true)?;
                    stack.push(Value::yr(r.id)); // one rc for the var, one for it's running lifetime
                } else {
                    let f = CallFrame::new(self, callable, args, stack.len())?;
                    call_stack.frames.push(f);
                }
            }
            OpCode::AWAIT => {
                let yr = stack.pop()?;
                if yr.is(VT_YR) {
                    let y = yr.get_yr().unwrap();
                    let cur = cur_yr().unwrap();
                    if y.id == cur_yr().unwrap().id {
                        yr.put();
                        return Err(vm_error!("A Y routine cannot wait on itself"));
                    }
                    let _lock = y.lock();
                    let state = y.state();
                    if state.state == Stopped {
                        if let Some(e) = state.error.clone() {
                            yr.put();
                            return Err(e);
                        } else {
                            stack.push(
                                state
                                    .ret_value
                                    .clone()
                                    .map(|v| v.get())
                                    .unwrap_or_else(|| Value::null()),
                            );
                        }
                    } else {
                        let me = cur.clone();
                        let my_state = me.state();
                        my_state.state = Waiting;
                        y.add_watcher(me);

                        stack.push(yr); // push back, this instruction will be restarted when ready
                        frame.ip = this_ip;
                        return Ok(StepResult::Yield); // yield to other yr until this is awoken
                    }
                    yr.put();
                } else {
                    yr.put();
                    return Err(vm_error!("Not an awaitable"));
                }
            }
            OpCode::RET => {
                let ret_val = if stack.is_empty() {
                    Value::null()
                } else {
                    stack.pop()?
                };
                stack.push(ret_val);
                return Ok(StepResult::Return);
            }
            OpCode::NEW_OBJ => {
                let o = Value::object(HashMap::new());
                stack.push(o);
            }
            OpCode::GET_ATTR => {
                let key = stack.pop()?;
                let obj = stack.pop()?;
                let a = do_after(
                    || obj.get_obj_type()?.load_attr(obj, key),
                    || {
                        key.put();
                        obj.put();
                    },
                )?;
                if let Some(attr) = a {
                    stack.push(attr);
                } else {
                    return Err(runtime_error!("No attribute: {}.{}", obj, key));
                }
            }
            OpCode::SET_ATTR => {
                let val = stack.pop()?;
                let key = stack.pop()?;
                let obj = stack.pop()?;
                let out = || {
                    val.put();
                    key.put();
                    obj.put();
                };
                let tp = do_on_err(
                    || obj.get_obj_type(),
                    || {
                        out();
                    },
                )?;
                if let Some(setter) = tp.set_attr {
                    do_after(
                        || setter(obj, key, val),
                        || {
                            out();
                        },
                    )?;
                } else {
                    out();
                }
            }

            OpCode::AND | OpCode::OR | OpCode::XOR | OpCode::SHL | OpCode::SHR | OpCode::LSHR => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                if a.is_int() && b.is_int() {
                    let x = a.get_int()?;
                    let y = b.get_int()?;
                    match opcode {
                        OpCode::AND => stack.push(Value::int(x & y)),
                        OpCode::OR => stack.push(Value::int(x | y)),
                        OpCode::XOR => stack.push(Value::int(x ^ y)),
                        OpCode::SHL => stack.push(Value::int((x).wrapping_shl(y as u32))),
                        OpCode::SHR => stack.push(Value::int((x).wrapping_shr(y as u32))),
                        OpCode::LSHR => {
                            stack.push(Value::int((x as u64).wrapping_shr(y as u32) as i64))
                        }
                        _ => unreachable!(),
                    }
                } else {
                    a.put();
                    b.put();
                    return Err(type_error!(
                        "Invalid types for bitwise {}: {} and {}",
                        opcode.to_string(),
                        a,
                        b
                    ));
                }
            }
            OpCode::NOT => {
                let a = stack.pop()?;
                stack.push(Value::int(!do_on_err(
                    || a.get_int(),
                    || {
                        a.put();
                    },
                )?));
            }
            OpCode::RANGE => {
                let inclusive = Self::pop_value(stack, |v| v.get_bool())?;
                let end = Self::pop_value(stack, |v| v.get_int())?;
                let start = Self::pop_value(stack, |v| v.get_int())?;
                let r = Value::range(Range::new(start, end, inclusive));
                stack.push(r);
            }
            OpCode::ITER_NEW => {
                let obj = stack.pop()?;
                let tp = do_on_err(
                    || obj.get_obj_type(),
                    || {
                        obj.put();
                    },
                )?;
                if tp.iter.is_none() {
                    let e = type_error!("{:?} is not iterable", obj);
                    obj.put();
                    return Err(e);
                }
                let it = do_on_err(
                    || tp.iter.unwrap()(obj),
                    || {
                        obj.put();
                    },
                )?;
                obj.put();
                stack.push(it);
            }
            OpCode::THROW => {
                let err = stack.pop()?;
                if err.is(VT_ERROR) {
                    let e = err.get_error().unwrap().clone();
                    err.put();
                    return Err(e);
                }
                let msg = err.get_str()?.to_string();
                err.put();
                return Err(YsError::with_kind_message(
                    CustomError("UserError".to_string()),
                    msg,
                ));
            }
            OpCode::CLOSURE => {
                let func_const_idx = Self::fetch_next_u32(frame, func)? as usize;
                let callee_func_idx = match module.constants.get(func_const_idx) {
                    Some(Constant::Function(idx)) => *idx as usize,
                    _ => {
                        return Err(YsError::with_kind_message(
                            RuntimeError,
                            format!(
                                "CLOSURE target constant {} is not a function",
                                func_const_idx
                            ),
                        ));
                    }
                };

                // Closures over native functions are not supported
                let callee_func = module.functions.get(callee_func_idx).ok_or_else(|| {
                    runtime_error!(
                        "Couldn't find function in module '{}', index: '{}'",
                        module.name.as_str(),
                        callee_func_idx
                    )
                })?;
                if callee_func.is_native() {
                    return Err(YsError::with_kind_message(
                        RuntimeError,
                        format!(
                            "Cannot create closure over native function '{}'",
                            func.name.as_str()
                        ),
                    ));
                }

                let num_upvalues = Self::fetch_next_u32(frame, func)? as usize;
                let mut upvalues = Vec::with_capacity(num_upvalues);

                for _ in 0..num_upvalues {
                    let descriptor = Self::fetch_next_u32(frame, func)?;
                    let is_local = (descriptor & (1 << 31)) == 0;
                    let index = (descriptor & !(1 << 31)) as usize;

                    if is_local {
                        // Capture a local of the current frame. The slot's `.1` field
                        // records the UpValue heap index; if it already holds one we
                        // reuse it so two closures capturing the same slot share a
                        // single UpValue object (and it gets closed exactly once).
                        let uv = {
                            if index >= call_frame.local_variables.len() {
                                call_frame
                                    .local_variables
                                    .resize(index + 1, (Value::null(), Value::null()));
                            }
                            if !call_frame.local_variables[index].1.is_null() {
                                call_frame.local_variables[index].1.get()
                            } else {
                                // new upvalue, onwer is the new closure
                                let v = Value::upvalue(UpValue::new(frame_idx, index));
                                call_frame.local_variables[index].1 = v;
                                v
                            }
                        };
                        upvalues.push(uv);
                    } else {
                        // Capture an upvalue already held by the current frame's closure.
                        let uv = frame.upvalues[index];
                        upvalues.push(uv.get());
                    }
                }

                let callable: Value = if upvalues.is_empty() {
                    Value::func(Func {
                        module_idx: module_idx as u32,
                        func_idx: callee_func_idx as u32,
                    })
                } else {
                    Value::closure(Closure {
                        func: Func {
                            module_idx: module_idx as u32,
                            func_idx: callee_func_idx as u32,
                        },
                        upvalues,
                    })
                };

                if callee_func.is_exported() {
                    let m = self.get_module(module_idx)?;
                    m.add_export(callee_func.name.clone(), callable.get());
                }

                stack.push(callable);
            }
            OpCode::LOAD_UPVALUE => {
                let uv_slot = Self::fetch_next_u32(frame, func)? as usize;
                let uv = frame.upvalues[uv_slot];

                let val = match uv.get_upvalue()? {
                    UpValue::Closed(val) => *val,
                    UpValue::Open {
                        frame_index,
                        slot_index,
                    } => call_stack.frames[*frame_index].local_variables[*slot_index].0,
                };
                stack.push(val.get());
            }
            OpCode::STORE_UPVALUE => {
                let uv_slot = Self::fetch_next_u32(frame, func)? as usize;
                let val = stack.pop()?;
                // let closure = self.get_closure(frame.closure)?;
                let uv = frame.upvalues[uv_slot];

                match uv.get_upvalue()? {
                    UpValue::Closed(v) => *v = val,
                    UpValue::Open {
                        frame_index,
                        slot_index,
                    } => {
                        let frame_idx = *frame_index;
                        let slot_idx = *slot_index;
                        call_stack.frames[frame_idx].local_variables[slot_idx].0 = val;
                    }
                }
            }
            OpCode::CALL_FINALLY => {
                let fip = Self::fetch_next_u32(frame, func)? as usize;
                let resume_ip = frame.ip;
                let ex = self
                    .get_ex_entry_by_finally_ip(func, fip as u32)
                    .ok_or_else(|| vm_error!("finally ip not found"))?;
                frame.pending_finally.push(PendingFinally {
                    start_ip: fip as u32,
                    end_ip: ex.finally_ip.unwrap().1,
                    resume_ip: resume_ip as u32,
                });
                frame.ip = fip;
            }
            OpCode::EXIT_FINALLY => {
                let resume = Self::fetch_next_u32(frame, func)? as usize;
                if let Some(msg) = call_stack.pending_rethrow.take() {
                    return Err(msg);
                }
                if let Some(p) = frame.pending_finally.pop() {
                    frame.ip = p.resume_ip as usize;
                } else {
                    frame.ip = resume;
                }
            }
            OpCode::EXIT_BLOCK => {
                let idx = Self::fetch_next_u32(frame, func)? as usize;
                // println!("exit_block: {}", idx);
                for i in idx..call_frame.local_variables.len() {
                    CallFrame::drop_local(&mut call_frame.local_variables[i]);
                }
            }
            OpCode::NEW_ARRAY => {
                let num_elems = Self::fetch_next_u32(frame, func)? as usize;
                let mut elems = Vec::with_capacity(num_elems);
                for _ in 0..num_elems {
                    elems.push(stack.pop()?);
                }
                elems.reverse();
                stack.push(Value::array(elems));
            }
            OpCode::LOAD_MODULE => {
                let module_path_idx = Self::fetch_next_u32(frame, func)? as usize;
                let module_path = match module.constants.get(module_path_idx) {
                    Some(Constant::String(s)) => s.clone(),
                    _ => {
                        return Err(YsError::with_kind_message(
                            RuntimeError,
                            "LOAD_MODULE arg must be a string constant".to_string(),
                        ));
                    }
                };
                let m = self.load_module(&module_path)?;
                stack.push(Value::module(m.1 as u32));
            }
        }

        Ok(StepResult::Continue)
    }
}
