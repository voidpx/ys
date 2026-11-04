use std::{
    cell::{RefCell, UnsafeCell},
    collections::{HashMap, VecDeque},
    ops::DerefMut,
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{
            AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    thread::{self, JoinHandle},
};

use crate::{
    argument_error, builtin,
    error::{
        YsError,
        YsErrorKind::{CustomError, IllegalArgument, RuntimeError, TypeError, VMError},
    },
    event::start_event_poller,
    file,
    heap::Heap,
    mloader::{ModuleLoader, YS_MLOADER},
    module::{Constant, Function, Module},
    native::{self, NATIVE_MODULE_LOADER},
    opcodes::OpCode,
    rt::{
        CallFrame, CallResult, CallStack, Callable, Closure, Frame, Func, Iterator, Range, Stack,
        TYPE_SHIFT, UpValue, VT_ARRAY, VT_ERROR, VT_OBJECT, VT_RANGE, VT_STRING, VT_UPVALUE, VT_YR,
        Value, YsCallFrame, YsResult, check_args,
    },
    runtime_error, type_error,
    utility::{Monitored, Notify},
    vm_error,
    yr::{
        YrExecState,
        YrState::{self, RUNNABLE, STOPPED, WAITING},
        YsRoutine,
    },
};

pub trait InteractiveModule: Send + Sync + std::fmt::Debug {
    fn done_eval(&self, error: Option<YsError>);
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
#[derive(Debug)]
pub struct YsThread {
    id: u64,
    vm: Arc<YsVM>,
    handle: Option<JoinHandle<()>>,
    cur_yr: Option<Arc<YsRoutine>>,
}

impl YsThread {
    pub fn new(vm: Arc<YsVM>) -> Self {
        Self {
            handle: None,
            cur_yr: None,
            id: THREAD_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vm,
        }
    }
}

#[derive(Debug)]
pub struct YsVM {
    pub heap: Heap,

    pub workers: RwLock<HashMap<u64, Arc<Mutex<YsThread>>>>,
    pub modules: RwLock<ModuleList>,

    // mutate only before any new threads are started
    pub mloaders: UnsafeCell<Vec<&'static dyn ModuleLoader>>,

    pub runq: RunQueue,
    pub ys_routines: Monitored<HashMap<u64, Arc<YsRoutine>>>,
    pub config: YsVMConfig,

    pub main_yr_id: AtomicU64,
}

unsafe impl Send for YsVM {}
unsafe impl Sync for YsVM {}

pub fn do_with_cur_thread<F, R>(f: F) -> R
where
    F: FnOnce(&mut YsThread) -> R,
{
    let mut result: Option<R> = None;
    CUR_THREAD.with_borrow(|t| {
        let a = t.as_ref().unwrap();
        let mut l = a.lock().unwrap();
        result = Some(f(l.deref_mut()));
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
    yrs: AtomicU64,
    waiters: AtomicU32,
}

impl RunQueue {
    pub fn new() -> RunQueue {
        RunQueue {
            q: Mutex::new(VecDeque::new()),
            cond: Condvar::new(),
            yrs: AtomicU64::new(0),
            waiters: AtomicU32::new(0),
        }
    }

    pub fn next_yr(&self) -> Arc<YsRoutine> {
        let ctid = cur_thread_id();
        let mut l = self.q.lock().unwrap();
        loop {
            let found: Option<usize> = l.iter().position(|r| {
                Some(r.state().exec_thread_id)
                    .filter(|&tid| tid < 0 || tid as u64 == ctid)
                    .is_some()
            });
            if let Some(i) = found {
                let yr = l.remove(i).unwrap();
                self.yrs.fetch_sub(1, Relaxed);
                // println!("thread: {} picked yr: {}", ctid, yr.id);
                return yr;
            } else if !l.is_empty() {
                // there are tasks in the queue, but they all belong to other threads, wake up one
                self.cond.notify_one();
            }
            self.waiters.fetch_add(1, Acquire);
            l = self.cond.wait(l).unwrap();
            self.waiters.fetch_sub(1, Release);
        }
    }

    pub fn enqueue(&self, r: Arc<YsRoutine>) {
        r.state().state = RUNNABLE;
        let mut l = self.q.lock().unwrap();
        // println!("enqueueing yr: {}", r.id);
        l.push_back(r);
        self.yrs.fetch_add(1, Relaxed);
        if self.waiters.load(Acquire) == 0
            && cur_vm().workers.read().unwrap().len()
                < thread::available_parallelism().unwrap().get()
        {
            // no one is waiting
            cur_vm().new_worker();
        }
        self.cond.notify_one();
    }
}

thread_local! {
    static CUR_THREAD: RefCell<Option<Arc<Mutex<YsThread>>>> = RefCell::new(None);

}

#[derive(Debug, Clone, Copy)]
pub struct YsVMConfig {
    pub debug: bool,
    pub sched_quota: u32,
    pub enable_gc: bool,
    pub interactive: Option<&'static dyn InteractiveModule>,
}

impl YsVMConfig {
    pub fn new(debug: bool) -> Self {
        Self {
            debug,
            sched_quota: 50,
            enable_gc: false,
            interactive: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepResult {
    Continue, // continue with next instruction
    Return,   // function return
    Yield,    // yield to other routines
}

impl YsVM {
    pub fn new(config: YsVMConfig) -> Arc<YsVM> {
        let vm = Arc::new(YsVM {
            heap: Heap::new(),
            modules: RwLock::new(ModuleList::new()),
            mloaders: UnsafeCell::new(Vec::new()),
            workers: RwLock::new(HashMap::new()),
            runq: RunQueue::new(),
            ys_routines: Monitored::new(HashMap::new()),
            config,
            main_yr_id: AtomicU64::new(0),
        });
        vm
    }

    pub fn get_module_loaders(&self) -> &'static Vec<&'static dyn ModuleLoader> {
        unsafe { &*self.mloaders.get() }
    }

    pub fn new_yr(
        self: &Arc<Self>,
        callable: Callable,
        args: Vec<Value>,
        add_to_runq: bool,
    ) -> Result<Arc<YsRoutine>, YsError> {
        let mut r = Arc::new(YsRoutine::new(callable.clone(), args.clone()));

        let id = r.as_ref() as *const YsRoutine as u64;
        Arc::get_mut(&mut r).unwrap().id = id;

        // close upvalues of the closure
        if let Some(cyr) = cur_yr() {
            let s = cyr.state();
            if let Some(f) = s.call_stack.frames.last_mut() {

                // TODO: close upvalues
                // f.close_upvalues();
            }
        }
        // newly create, fine without locking
        r.state()
            .call_stack
            .frames
            .push(CallFrame::new(self, args, callable.clone())?);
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
    ) -> Result<Option<Value>, YsError> {
        let mut ret_value: Option<Value> = None;
        if module.ex_module.is_none() {
            let f = module.load_function("__init__@0").ok_or_else(|| {
                runtime_error!("Module init function not found: {}", &module.name)
            })?;
            let r = self.call_func(module_idx, f.0, Vec::new())?;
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
    ) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
        let idx: usize;
        {
            let mut lock = self.modules.write().unwrap();
            let list = &mut *lock;
            if let Some(m) = list.module_refs.get(&m.name) {
                return Ok((*self.wait_for_module_init(&list.modules[*m]), *m, None));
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
        f: impl Fn(&dyn ModuleLoader, P) -> Result<Module, YsError>,
    ) -> Result<&'static Module, YsError>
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
            return Err(YsError::with_kind_message(
                VMError,
                "No module loader".to_string(),
            ));
        }
    }

    fn load_module_from_path(self: &Arc<Self>, path: &str) -> Result<&'static Module, YsError> {
        let m = self.do_for_each_loader(path, |l, p| l.resolve_load(p))?;
        Ok(m)
    }

    fn load_module_from_bc(self: &Arc<Self>, bc: &[u8]) -> Result<&'static Module, YsError> {
        let m = self.do_for_each_loader(bc, |l, b| {
            let mut r: &[u8] = b;
            l.load_module(&mut r)
        })?;
        Ok(m)
    }

    fn wait_for_module_init<'a>(&self, module: &'a LoadedModule) -> &'a LoadedModule {
        module.module.wait_for_init();
        module
    }

    pub fn load_module(
        self: &Arc<Self>,
        path: &str,
    ) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
        {
            let mut lock = self.modules.write().unwrap();
            let list = &mut *lock;
            if let Some(i) = list.path_refs.get(path) {
                let mp = &list.modules[*i];
                return Ok((*self.wait_for_module_init(mp), *i, None));
            }
        }

        let m = self.load_module_from_path(path)?;
        self.init_add_module(m, Some(path))
    }

    pub fn load_module_bc(
        self: &Arc<Self>,
        bc: &[u8],
    ) -> Result<(LoadedModule, usize, Option<Value>), YsError> {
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

    fn start_gc(self: &Arc<Self>) {
        // TODO: start GC thread
    }

    /// first thing to do when a vm starts running
    fn init(self: &Arc<Self>) {
        // set the thread for the vm
        CUR_THREAD.set(Some(Arc::new(Mutex::new(YsThread::new(self.clone())))));
        start_event_poller(|f| {
            self.new_thread(f);
        });
        self.register_std();

        native::register_native_modules(|m| {
            builtin::register(m);
            file::register(m);
            // TODO: register other native modules
        });
        if self.config.enable_gc {
            self.start_gc();
        }
    }

    fn handle_mod_err(self: &Arc<Self>, e: YsError) {
        eprintln!(
            "{}: {}. trace:\n{}",
            e.kind,
            e.message.as_deref().unwrap_or(""),
            e.stack_trace.format()
        );
    }

    /// Find & load the module from mod_path and run
    pub fn run(self: Arc<Self>, mod_path: &str) -> u8 {
        self.init();
        // load executes the module
        let r = self.load_module(mod_path);
        let m = if let Err(e) = r {
            self.handle_mod_err(e);
            return 1;
        } else {
            r.unwrap()
        };

        self.wait_for_routines();
        self.return_value(m.2)
    }

    pub fn run_module(self: Arc<Self>, module: &'static Module) -> u8 {
        self.init();
        let r = self.init_add_module(module, None);
        if r.is_err() {
            println!(
                "Error running module: {}: {}",
                module.name.as_str(),
                r.unwrap_err().message.unwrap_or_else(|| "".to_string())
            );
            return 1;
        }
        0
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
    pub fn try_run_bc(self: Arc<Self>, bc: &[u8]) -> Result<u8, YsError> {
        self.init();
        let (_, _, ret) = self.load_module_bc(bc)?;
        self.wait_for_routines();
        Ok(self.return_value(ret))
    }

    /// Block until every spawned Y routine has stopped. Returns immediately when
    /// no Y routine was ever spawned.
    fn wait_for_routines(&self) {
        self.ys_routines
            .wait_until(|rs| rs.values().all(|r| r.state().state == STOPPED));
    }

    fn new_thread<F>(self: &Arc<Self>, f: F) -> Arc<Mutex<YsThread>>
    where
        F: FnOnce() -> () + Send + 'static,
    {
        let t = Arc::new(Mutex::new(YsThread::new(self.clone())));
        {
            let t2 = t.clone();
            let mut locked = t.lock().unwrap();
            let th = &mut *locked;
            let jh = thread::spawn(move || {
                CUR_THREAD.set(Some(t2.clone()));
                {
                    // wait until the parent returns to continue so that
                    // YsThread is fully initialized (by the parent) when any of the code
                    // run in this thread gets to see it
                    let _wait = t2.lock().unwrap();
                }
                f();
            });
            th.handle = Some(jh);
        }
        t
    }

    pub fn new_worker(self: &Arc<Self>) {
        let t = self.new_thread(|| {
            let v = cur_vm();
            loop {
                let y = v.runq.next_yr();
                _ = v.run_yroutine(y, false);
            }
        });
        let mut l = self.workers.write().unwrap();
        l.insert(t.lock().unwrap().id, t.clone());
    }

    pub fn call_func(
        self: &Arc<Self>,
        module_idx: usize,
        func_idx: usize,
        args: Vec<Value>,
    ) -> Result<CallResult, YsError> {
        let closure = Callable::Func(Func {
            module_idx: module_idx as u32,
            func_idx: func_idx as u32,
        });

        let mut yr = self.new_yr(closure, args, false)?;
        let id = yr.id;

        if self.main_yr_id.load(Relaxed) == 0 {
            self.main_yr_id.store(id, Relaxed);
        }

        {
            let _lock = yr.lock();
            yr.state().exec_thread_id = cur_thread_id() as i64; // bind to current thread id
        }

        loop {
            self.run_yroutine(yr.clone(), id == yr.id)?;
            if yr.id == id {
                let _r = yr.lock();
                let s = yr.state();
                if s.state == STOPPED {
                    if let Some(ref e) = s.error {
                        return Err(e.clone());
                    } else {
                        return Ok(CallResult::Return(s.ret_value));
                    }
                }
            }
            yr = self.runq.next_yr();
        }
    }

    fn exit_yroutine(&self, r: &Arc<YsRoutine>, s: &mut YrExecState, error: Option<YsError>) {
        if let Some(e) = error {
            s.error = Some(e);
        } else {
            if !s.stack.is_empty() {
                s.ret_value = Some(s.stack.pop().unwrap());
            }
        }
        s.state = STOPPED;
        r.exit();
        self.ys_routines.do_mut(
            |yl| {
                // yl.remove(&r.id); // don't remove it yet as others might be waiting on it
            },
            Notify::All,
        );
    }

    // advances the ys routine until either it returns/yields or it's time to reschedule
    pub fn run_yroutine(
        self: &Arc<Self>,
        yr: Arc<YsRoutine>,
        no_yield: bool,
    ) -> Result<(), YsError> {
        set_cur_yr(Some(yr.clone()));
        let ret = self.run_yroutine0(yr, no_yield);
        set_cur_yr(None);
        ret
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
            stack.data.clear();
            let im = self.config.interactive.unwrap();
            im.done_eval(error);
            // resume: reset ip, module & function
            let frame = cs.frames.last_mut().unwrap();
            match &mut frame.frame {
                Frame::YsCallFrame(f) => {
                    f.ip = 0;
                    f.func = f.module.get_function(f.func_index).unwrap();
                }
                _ => unreachable!(),
            }
            true
        } else {
            false
        }
    }

    // advances the ys routine until either it returns/yields or it's time to reschedule
    pub fn run_yroutine0(
        self: &Arc<Self>,
        yr: Arc<YsRoutine>,
        no_yield: bool,
    ) -> Result<(), YsError> {
        let _lock = yr.lock();
        let r = yr.state();

        r.state = YrState::RUNNING;
        let mut steps: u32 = 0;
        loop {
            {
                let ret = self.step(&mut r.stack, &mut r.call_stack);
                steps += 1;

                if let Ok(b) = ret {
                    match b {
                        StepResult::Return => {
                            if self.handle_interactive(&yr, &mut r.call_stack, &mut r.stack, None) {
                                continue;
                            }
                            self.pop_frame(&mut r.call_stack);
                            if r.call_stack.frames.is_empty() {
                                self.exit_yroutine(&yr, r, None);
                                return Ok(()); // routine completed
                            }
                        }
                        StepResult::Yield => {
                            // volentarily yielding, step() handles the wait state/requeue, just return here
                            return Ok(()); // yield to next routine
                        }
                        _ => {}
                    }
                } else if let Err(e) = ret {
                    if !self.handle_exception(&mut r.call_stack, &mut r.stack, e.clone()) {
                        if self.handle_interactive(
                            &yr,
                            &mut r.call_stack,
                            &mut r.stack,
                            Some(e.clone()),
                        ) {
                            continue;
                        }
                        self.exit_yroutine(&yr, r, Some(e.clone()));
                        return Err(e);
                    }
                }
                if !no_yield && steps >= self.config.sched_quota && self.runq.yrs.load(Relaxed) > 0
                {
                    self.runq.enqueue(yr.clone());
                    return Ok(()); // yield to next routine
                }
            }
        }
    }

    fn handle_exception(
        &self,
        call_stack: &mut CallStack,
        stack: &mut Stack,
        error: YsError,
    ) -> bool {
        call_stack.pending_rethrow = None;
        call_stack.current_exception = Some(error.clone());

        while let Some(frame) = call_stack.frames.last_mut() {
            match &mut frame.frame {
                Frame::NativeMethodFrame(_) => {}
                Frame::YsCallFrame(f) => {
                    let func = &self
                        .get_module(f.module_idx as usize)
                        .unwrap()
                        .module
                        .get_function(f.func_index as usize)
                        .unwrap();
                    let current_ip = f.ip as u32;

                    // Find the innermost matching entry (highest depth)
                    let entry = func
                        .exception_table
                        .entries
                        .iter()
                        .filter(|e| current_ip >= e.start_ip && current_ip <= e.end_ip)
                        .max_by_key(|e| e.depth);

                    if let Some(entry) = entry {
                        if let Some(catch_ip) = entry.catch_ip {
                            // Catch handles the exception; finally (if any) runs via
                            // the normal-path jump after the catch body.
                            f.ip = catch_ip as usize;
                            stack.push(Value::error(error));
                            return true;
                        }
                        if let Some(finally_ip) = entry.finally_ip {
                            // Run finally body with pending rethrow so EXIT_FINALLY
                            // propagates the exception afterward.
                            call_stack.pending_rethrow = Some(error);
                            f.ip = finally_ip as usize;
                            return true;
                        }
                        // Entry with neither catch nor finally — skip (shouldn't exist)
                    }
                }
            }

            // Pop frame if not caught here
            if call_stack.len() > 1 {
                self.pop_frame(call_stack);
            } else {
                break;
            }
        }

        false
    }

    pub fn get_module(&self, idx: usize) -> Result<LoadedModule, YsError> {
        let mlist = &*self.modules.read().unwrap();
        let m = *mlist.modules.get(idx).ok_or_else(|| {
            YsError::with_kind_message(VMError, format!("Module not found, idx: {}", idx))
        })?;
        Ok(m)
    }

    fn pop_frame(&self, call_stack: &mut CallStack) {
        // pop first so that it won't prevent garbage collection of objects referenced by the frame
        let frame = call_stack.frames.pop().unwrap();
        frame.done();
        // Always close upvalues referenced by the frame's local variables.
        // A frame can have upvalue references in its locals even when its
        // own closure has no captured variables (e.g. when a nested closure
        // captured the variable and the intermediate function doesn't).

        // frame.close_upvalues();

        // frame.local_variables.iter().for_each(|(v, u)| {
        //     // u.put();
        //     // v.put();
        // });
    }

    fn fetch_next_u32(frame: &mut YsCallFrame, func: &Function) -> Result<u32, YsError> {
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

    /// call A, if it returns an error, call F and return the error
    fn do_on_err<A, R, F>(a: A, f: F) -> YsResult<R>
    where
        A: Fn() -> YsResult<R>,
        F: Fn(),
    {
        a().or_else(|e| {
            f();
            Err(e)
        })
    }

    /// call A, and then call F irrespective of whether A returns an error or not, returns the result of A
    fn with_cleanup<A, R, F>(a: A, f: F) -> YsResult<R>
    where
        A: Fn() -> YsResult<R>,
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

    /// pop the value from the stack, call A on it, put() the value in case A returns error
    #[inline]
    fn pop_value<R, A>(stack: &mut Stack, a: A) -> YsResult<R>
    where
        A: Fn(Value) -> YsResult<R>,
    {
        let v = stack.pop()?;
        Self::do_on_err(|| a(v), || { v.put(); })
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
        match &mut call_frame.frame {
            Frame::NativeMethodFrame(f) => {
                let args: &[Value] = &call_frame
                    .local_variables
                    .iter()
                    .map(|e| e.0)
                    .collect::<Vec<Value>>();
                let r = (f.method)(f.this, args)?;
                match r {
                    CallResult::Restart | CallResult::Yield => {
                        return Ok(StepResult::Yield);
                    }
                    CallResult::Return(o) => {
                        stack.push(o.unwrap_or(Value::null()));
                        return Ok(StepResult::Return);
                    }
                }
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
            match r {
                CallResult::Return(val) => {
                    if let Some(result) = val {
                        stack.push(result);
                    } else {
                        stack.push(Value::null());
                    }
                    return Ok(StepResult::Return);
                }
                CallResult::Yield => {
                    // this function call has finished, but the yr maybe
                    stack.push(Value::null());
                    self.pop_frame(call_stack);
                    return Ok(StepResult::Yield);
                }
                CallResult::Restart => {
                    // has to be restarted next time
                    return Ok(StepResult::Yield);
                }
            }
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
                let code = if frame.ip < func.instructions.len() {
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
                        .resize(idx + 1, (val, Value::null()));
                } else {
                    let old = call_frame.local_variables[idx].0;
                    call_frame.local_variables[idx].0 = val;
                    old.put();
                }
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
                let t = a.get_obj_type()?;
                // fallback
                #[inline]
                fn eq(this: Value, args: &[Value]) -> YsResult<CallResult> {
                    Ok(CallResult::Return(Some(Value::bool(this == args[0]))))
                }
                let op = match opcode {
                    OpCode::ADD => t.operators.add,
                    OpCode::SUB => t.operators.sub,
                    OpCode::MUL => t.operators.mul,
                    OpCode::DIV => t.operators.div,
                    OpCode::MOD => t.operators.rem,
                    OpCode::EQ => t.operators.eq.or_else(|| Some(eq)),
                    OpCode::LT => t.operators.lt,
                    _ => {
                        return Err(vm_error!("unreachable"));
                    }
                };
                if let Some(f) = op {
                    let r = f(a, std::slice::from_ref(&b))?;
                    if let CallResult::Return(Some(ret)) = r {
                        stack.push(ret);
                    } else {
                        stack.push(Value::null());
                    }
                    a.put();
                    b.put();
                } else {
                    a.put();
                    b.put();
                    return Err(type_error!(
                        "Invalid types for {}: {} and {}",
                        opcode.to_string(),
                        a,
                        b
                    ));
                }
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
                let callable = Self::pop_value(stack, |v| v.get_callable())?;
                let num_args = Self::fetch_next_u32(frame, func)? as usize;
                let mut args = Vec::with_capacity(num_args);
                for _ in 0..num_args {
                    args.push(stack.pop()?);
                }

                args.reverse();
                if is_yr {
                    // start another Y routine
                    let r = self.new_yr(callable, args, true)?;
                    stack.push(Value::yr(r.id));
                } else {
                    let f = CallFrame::new(self, args, callable)?;
                    call_stack.frames.push(f);
                }
            }
            OpCode::AWAIT => {
                let yr = stack.pop()?;
                if yr.is(VT_YR) {
                    let i = yr.get_yr_id().unwrap();
                    let cur = cur_yr().unwrap();
                    if i == cur_yr().unwrap().id {
                        return Err(vm_error!("A Y routine cannot wait on itself"));
                    }
                    let r = self.ys_routines.do_read(|m| {
                        let r = m.get(&i);
                        if let Some(a) = r {
                            Some(a.clone())
                        } else {
                            None
                        }
                    });
                    if r.is_none() {
                        stack.push(Value::null());
                    } else {
                        let y = r.unwrap();
                        let _lock = y.lock();
                        let state = y.state();
                        if state.state == STOPPED {
                            stack.push(state.ret_value.unwrap_or_else(|| Value::null()));
                            self.ys_routines.do_mut(
                                |reg| {
                                    reg.remove(&y.id);
                                },
                                Notify::None,
                            );
                        } else {
                            let me = cur.clone();
                            let my_state = me.state();
                            my_state.state = WAITING;
                            y.add_watcher(me);

                            stack.push(yr); // push back, this instruction will be restarted when ready
                            frame.ip = this_ip;
                            return Ok(StepResult::Yield); // yield to other yr until this is awoken
                        }
                    }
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
                let a = Self::with_cleanup(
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
                let key_val = stack.pop()?;
                let key = Self::do_on_err(|| key_val.get_str(), || { key_val.put(); })?;
                let obj_val = stack.pop()?;
                let obj_map = Self::do_on_err(|| obj_val.get_object(), || {obj_val.put();})?;
                let old = obj_map.insert(key.to_string(), val);
                if let Some(o) = old {
                    o.put();
                }
                key_val.put();
                obj_val.put();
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
                stack.push(Value::int(!Self::do_on_err(|| a.get_int(), || {a.put();})?));
            }
            OpCode::RANGE => {
                let end = Self::pop_value(stack, |v| v.get_int())?;
                let start = Self::pop_value(stack, |v| v.get_int())?;
                let r = Value::range(Range::new_exclusive(start, end));
                stack.push(r);
            }
            OpCode::RANGE_INC => {
                let end = Self::pop_value(stack, |v| v.get_int())?;
                let start = Self::pop_value(stack, |v| v.get_int())?;
                let r = Value::range(Range::new_inclusive(start, end));
                stack.push(r);
            }
            OpCode::REVERSE => {
                // let val = stack.pop()?;
                // if val.is(VT_RANGE) {
                //     let range = val.get_range()?.reversed();
                //     stack.push(Value::range(range));
                // } else if val.is(VT_ARRAY) {
                //     let arr = val.get_array()?;
                //     arr.reverse();
                //     stack.push(Value::array(arr.to_vec()));
                // }
                // return Err(type_error!(
                //     "'.rev()' requires a range or an array, got {:?}",
                //     val
                // ));
            }
            OpCode::ITER_NEW => {
                let val = stack.pop()?;
                // Objects need a key snapshot taken now.
                let keys = if val.is(VT_OBJECT) {
                    val.get_object()?.keys().cloned().collect()
                } else {
                    Vec::new()
                };
                // let keys = match val {
                //     Value::ObjectRef(idx) => {
                //         let obj = self.heap.get_object(idx)?;
                //         let mut ks: Vec<String> = obj.keys().cloned().collect();
                //         ks.sort();
                //         ks
                //     }
                //     _ => Vec::new(),
                // };
                // Validate iterable type up-front.
                if !val.is(VT_ARRAY)
                    && !val.is(VT_STRING)
                    && !val.is(VT_RANGE)
                    && !val.is(VT_OBJECT)
                {
                    return Err(type_error!(
                        "Cannot iterate over {:?}: not an array, string, range, or object",
                        val
                    ));
                }
                // match val {
                //     Value::ArrayRef(_)
                //     | Value::StringRef(_)
                //     | Value::RangeRef(_)
                //     | Value::ObjectRef(_) => {}
                //     _ => {
                //         return Err(YsError::with_kind_message(
                //             TypeError,
                //             format!(
                //                 "Cannot iterate over {:?}: not an array, string, range, or object",
                //                 val
                //             ),
                //         ));
                //     }
                // }
                // Ranges advance from their `first` value; everything else from 0.
                let pos = if val.is(VT_RANGE) {
                    val.get_range()?.start
                } else {
                    0
                };
                let iter = Iterator {
                    source: val,
                    pos,
                    keys,
                };
                stack.push(Value::iterator(iter));
            }
            OpCode::ITER_NEXT => {
                stack.push(Value::bool(false));
                // let it = stack.pop()?;
                // let it_idx = match it {
                //     Value::IteratorRef(idx) => idx,
                //     _ => {
                //         return Err(YsError::with_kind_message(
                //             TypeError,
                //             format!("ITER_NEXT requires an iterator, got {:?}", it),
                //         ));
                //     }
                // };
                // // Snapshot the iterator state so we never hold both an
                // // immutable and a mutable borrow of `heap`.
                // let snapshot = self.heap.get_iterator(it_idx)?.clone();
                // let finished = match snapshot.source {
                //     Value::ArrayRef(src) => {
                //         let len = self.heap.get_array(src).map(|a| a.len())? as i64;
                //         snapshot.pos >= len
                //     }
                //     Value::StringRef(src) => {
                //         let s = self.heap.get_string(src)?;
                //         (s.chars().count() as i64) <= snapshot.pos
                //     }
                //     Value::RangeRef(src) => {
                //         let r = self.heap.get_range(src)?;
                //         !r.in_range(snapshot.pos)
                //     }
                //     Value::ObjectRef(_) => snapshot.pos as usize >= snapshot.keys.len(),
                //     _ => true,
                // };
                // if finished {
                //     stack.push(Value::Bool(false));
                // } else {
                //     // Step is +1 for arrays/strings/objects, +/-1 for ranges.
                //     let step = match snapshot.source {
                //         Value::RangeRef(src) => self.heap.get_range(src)?.step,
                //         _ => 1,
                //     };
                //     let value = match snapshot.source {
                //         Value::ArrayRef(src) => {
                //             let arr = self.heap.get_array(src)?;
                //             arr[snapshot.pos as usize].clone()
                //         }
                //         Value::StringRef(src) => {
                //             let s = self.heap.get_string(src)?;
                //             let ch = s.chars().nth(snapshot.pos as usize).unwrap();
                //             Value::Integer(ch as i64)
                //         }
                //         Value::RangeRef(src) => {
                //             let _r = self.heap.get_range(src)?;
                //             Value::Integer(snapshot.pos)
                //         }
                //         Value::ObjectRef(_) => {
                //             // Iterating an object yields its keys (as strings).
                //             let key = snapshot.keys[snapshot.pos as usize].clone();
                //             let key_idx = self.heap.alloc_string(key);
                //             Value::StringRef(key_idx)
                //         }
                //         _ => Value::Null,
                //     };
                //     // Advance the iterator position.
                //     let it2 = self.heap.get_iterator(it_idx)?;
                //     it2.pos = snapshot.pos + step;
                //     stack.push(value);
                //     stack.push(Value::Bool(true));
                // }
            }
            OpCode::THROW => {
                let err = stack.pop()?;
                if err.is(VT_ERROR) {
                    let e = err.get_error().unwrap().clone();
                    err.put();
                    return Err(e);
                }
                err.put();
                let msg = err.get_str()?.to_string();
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
                                call_frame.local_variables[index].1
                            } else {
                                let v = Value::upvalue(UpValue::new(frame_idx, index));
                                call_frame.local_variables[index].1 = v;
                                v
                            }
                        };
                        upvalues.push(uv.get());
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
            OpCode::EXIT_FINALLY => {
                let resume = Self::fetch_next_u32(frame, func)? as usize;
                if let Some(msg) = call_stack.pending_rethrow.take() {
                    return Err(msg);
                }
                frame.ip = resume;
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
            OpCode::ARRAY_LEN => {
                // let arr = stack.pop()?;
                // stack.push(Value::int(arr.get_array()?.len() as i64));
            }
            OpCode::ARRAY_GET => {
                let index_val = stack.pop()?;
                let index = Self::do_on_err(|| index_val.get_int(), || {index_val.put();})? as usize;
                let arr = stack.pop()?;
                let array = arr.get_array()?;
                let r = array.get(index).ok_or_else(|| {
                    argument_error!(
                        "ARRAY_GET index {} out of bounds (len {})",
                        index,
                        array.len()
                    )
                })?;
                stack.push(*r);
            }
            OpCode::ARRAY_PUSH => {
                let value = stack.pop()?;
                let arr = stack.pop()?;
                let array = arr.get_array()?;
                array.push(value);
                stack.push(arr);
            }
            OpCode::ARRAY_SET => {
                let value = stack.pop()?;
                let index = Self::pop_value(stack, |v| v.get_int())? as usize;

                let arr = Self::pop_value(stack, |v| v.get_array())?;
                if index >= arr.len() {
                    return Err(argument_error!(
                        "ARRAY_SET index {} out of bounds (len {})",
                        index,
                        arr.len()
                    ));
                }
                let old = arr[index];
                arr[index] = value;
                old.put();
            }
            // OpCode::TOSTR => {
            //     let val = stack.pop()?;
            //     let s = if val.is(VT_STRING) {
            //         stack.push(val);
            //     } else {
            //         stack.push(Value::string(format!("{:?}", val)));
            //     };
            //     // let s = match val {
            //     //     Value::StringRef(idx) => self.heap.get_string(idx)?.clone(),
            //     //     Value::Integer(i) => i.to_string(),
            //     //     Value::Float(f) => f.to_string(),
            //     //     Value::Bool(b) => b.to_string(),
            //     //     Value::Null => "null".to_string(),
            //     //     other => {
            //     //         return Err(YsError::with_kind_message(
            //     //             RuntimeError,
            //     //             format!("TOSTR target must be a string, got {:?}", other),
            //     //         ));
            //     //     }
            //     // };
            //     // let idx = self.heap.alloc_string(s);
            // }
            OpCode::IS_OBJ => {
                let val = stack.pop()?;
                stack.push(Value::bool(val.is(VT_OBJECT)));
            }
            OpCode::OBJECT_KEYS => {
                let obj = stack.pop()?;
                let key_strings: Vec<String> = obj.get_object()?.keys().cloned().collect();
                let mut keys: Vec<Value> = Vec::with_capacity(key_strings.len());
                for k in &key_strings {
                    keys.push(Value::string(k.clone()));
                }
                stack.push(Value::array(keys));
            }
        }

        Ok(StepResult::Continue)
    }

    // fn values_equal(&self, a: &Value, b: &Value) -> bool {
    //     match (a, b) {
    //         (Value::Null, Value::Null) => true,
    //         (Value::Integer(x), Value::Integer(y)) => x == y,
    //         (Value::Float(x), Value::Float(y)) => x == y,
    //         (Value::Bool(x), Value::Bool(y)) => x == y,
    //         (Value::Bool(x), Value::Integer(y)) => (*x && *y == 1) || (!*x && *y == 0),
    //         (Value::Integer(x), Value::Bool(y)) => (*y && *x == 1) || (!*y && *x == 0),
    //         (Value::StringRef(x), Value::StringRef(y)) => {
    //             if x == y {
    //                 return true;
    //             }
    //             match (self.heap.get_string(*x), self.heap.get_string(*y)) {
    //                 (Ok(s1), Ok(s2)) => s1 == s2,
    //                 _ => false,
    //             }
    //         }
    //         (Value::ObjectRef(x), Value::ObjectRef(y)) => x == y,
    //         (Value::ArrayRef(x), Value::ArrayRef(y)) => x == y,
    //         _ => false,
    //     }
    // }

    // /// Coerce a Value to i64, treating Bool as 0/1.
    // fn as_int(v: &Value) -> Option<i64> {
    //     match v {
    //         Value::Integer(i) => Some(*i),
    //         Value::Bool(b) => Some(if *b { 1 } else { 0 }),
    //         _ => None,
    //     }
    // }

    // fn values_less_than(&self, a: &Value, b: &Value) -> Result<bool, YsError> {
    //     match (a, b) {
    //         (Value::Integer(x), Value::Integer(y)) => Ok(x < y),
    //         (Value::Float(x), Value::Float(y)) => Ok(x < y),
    //         (Value::Integer(x), Value::Float(y)) => Ok((*x as f64) < *y),
    //         (Value::Float(x), Value::Integer(y)) => Ok(*x < (*y as f64)),
    //         (Value::Bool(x), Value::Bool(y)) => Ok(!x && *y), // false < true
    //         (Value::Bool(x), Value::Integer(y)) => Ok(if *x { 1 } else { 0 } < *y),
    //         (Value::Integer(x), Value::Bool(y)) => Ok(*x < if *y { 1 } else { 0 }),
    //         _ => Err(YsError::with_kind_message(
    //             TypeError,
    //             format!("Invalid comparison between {:?} and {:?}", a, b),
    //         )),
    //     }
    // }
}
