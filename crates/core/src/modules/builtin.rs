use std::{
    cmp::Ordering, collections::HashMap, io::{Write, stdout}, sync::{Arc, LazyLock, atomic::Ordering::Relaxed}, time::Duration,
};

use ys_macros::native_module;

use crate::{
    argument_error, event::{EventHandler, EventManager, PollEvent, get_event_manager}, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value, YsObject, YsResult, check_args, check_least_args}, runtime_error, vm::{YsVM, cur_yr}, yr::{YrWait, YsRoutine},
};

pub struct Builtin;

#[native_module]
impl Builtin {
    #[native("currentYr")]
    fn current_yr(_: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let r = cur_yr().map(|y| y.get().id).unwrap_or(0);
        Ok(CallResult::Return(Some(if r == 0 {
            Value::null()
        } else {
            Value::yr(r)
        })))
    }

    #[native("type")]
    fn get_type(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let t = args[0].get_obj_type()?;
        let v = Value::ys_type(t);
        Ok(CallResult::Return(Some(v)))
    }

    fn __render(args: &[Value]) -> String {
        let parts: Vec<String> = args
            .iter()
            .map(|a| {
                a.get_obj_type()
                    .unwrap()
                    .obj_to_string(*a)
                    .unwrap_or_else(|e| e.to_string())
            })
            .collect();
        parts.join(" ")
    }

    fn __emit(vm: &Arc<YsVM>, text: &str, newline: bool) {
        if let Some(sink) = vm.config.output_sink {
            sink.write(text, newline);
            return;
        }
        if newline {
            println!("{text}");
        } else {
            print!("{text}");
            stdout().flush().unwrap_or_default();
        }
    }

    #[native]
    fn print(vm: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let s = Self::__render(args);
        Self::__emit(&vm, &s, false);
        Ok(CallResult::Return(None))
    }

    #[native("println")]
    fn print_ln(vm: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let s = Self::__render(args);
        Self::__emit(&vm, &s, true);
        Ok(CallResult::Return(None))
    }

    #[native]
    fn gc(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        vm.gc();
        Ok(CallResult::Return(None))
    }

    #[native("getGCRounds")]
    fn get_gc_rounds(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let r = vm.gc_rounds();
        Ok(CallResult::Return(Some(Value::int(r as i64))))
    }

    #[native("getHeapObjectCount")]
    fn get_heap_objects(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let c = vm.heap.len();
        Ok(CallResult::Return(Some(Value::int(c as i64))))
    }

    #[native("getYrCount")]
    fn get_yr_count(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let c = vm.ys_routines.do_read(|m| m.len());
        Ok(CallResult::Return(Some(Value::int(c as i64))))
    }

    /// Collect a heap listing. Buffered rather than printed so the text can be
    /// routed through the output sink (stdout belongs to the DAP server).
    fn __heap_dump(vm: &YsVM) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(out, "Number of heap objects: {}", vm.heap.len());
        let buf = std::cell::RefCell::new(out);
        vm.heap.visit(|o| {
            let t = o.get_type();
            let _ = writeln!(
                buf.borrow_mut(),
                "  Heap Object ({:#x}): {}, RC: {}, marked: {}",
                o as *const YsObject<()> as usize,
                t.name(),
                o.rc.load(Relaxed),
                o.gc_marked
            );
        });
        buf.into_inner()
    }

    #[native("printHeapDump")]
    fn print_heap_dump(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let c = vm.heap.len();
        let out = Self::__heap_dump(&vm);
        Self::__emit(&vm, &out, false);
        Ok(CallResult::Return(Some(Value::int(c as i64))))
    }

    #[native("printVmDump")]
    fn print_vm_dump(vm: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        use std::cell::RefCell;
        use std::fmt::Write as _;
        let out = RefCell::new(String::new());
        {
            let mut o = out.borrow_mut();
            let _ = writeln!(o, "\n================ VM STATE ================");
            let _ = writeln!(o, "Number of workers:    {}", vm.workers.read().unwrap().len());
        }
        vm.ys_routines.do_read(|m| {
            let mut o = out.borrow_mut();
            let _ = writeln!(o, "Number of Y routines: {}", m.len());
            m.iter().for_each(|(k, v)| {
                let _ = writeln!(o, "  yr({}, {}), rc: {}", *k, v.name, v.get_ref_count());
            });
        });
        let cur_yr_id = cur_yr().map(|y| y.id).unwrap_or(0);
        let yrs: Vec<Arc<YsRoutine>> = vm
            .ys_routines
            .do_read(|m| m.iter().map(|(_, v)| v.clone()).collect());
        yrs.iter().for_each(|v| {
            let _lock;
            if v.id != cur_yr_id {
                // current yr was already locked
                _lock = v.lock();
            }
            let st = v.stack_trace();
            let sts;
            if st.is_ok() {
                sts = st.unwrap().format();
            } else {
                sts = st.unwrap_err().to_string();
            }
            let mut o = out.borrow_mut();
            let _ = writeln!(o, "------------------------");
            let _ = writeln!(o, "yr: {}, call stack:\n{}", v.id, sts);
            let stack = &v.state().stack;
            let _ = writeln!(o, "  stack objects: {}", stack.len());
            stack.data.iter().for_each(|item| {
                let _ = writeln!(o, "    {}({})", item.get_type_name().unwrap(), item);
            });
            let _ = writeln!(o, "------------------------");
        });

        {
            let mut o = out.borrow_mut();
            o.push_str(&Self::__heap_dump(&vm));
        }
        {
            let mut o = out.borrow_mut();
            let _ = writeln!(o, "==========================================\n");
        }

        let text = out.into_inner();
        Self::__emit(&vm, &text, false);
        Ok(CallResult::Return(None))
    }

    #[native("ByteArray")]
    fn new_byte_array(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let b: Vec<u8>;
        if args.len() < 1 {
            b = Vec::new();
        } else {
            let n = args[0].get_int()?;
            if n < 0 {
                return Err(argument_error!(
                    "ByteArray(capacity): capacity must be >= 0"
                ));
            }
            b = Vec::with_capacity(n as usize);
        }
        Ok(CallResult::Return(Some(Value::byte_array(b))))
    }

    #[native]
    fn sleep(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        if args.len() < 1 {
            return Err(argument_error!("sleep() required a time duration"));
        }
        let r = cur_yr().ok_or_else(|| runtime_error!("sleep() called outside a Y routine"))?;
        let i = args[0].get_int()? as u64;
        if i == 0 {
            return Ok(CallResult::Return(None));
        }
        let w = r.wait();
        let p = Box::leak(Box::new(w)) as *const YrWait as *const ();

        fn handler(h: &EventHandler, _: PollEvent) {
            let w = h.data as *const YrWait as *mut YrWait;
            let wt = unsafe { Box::from_raw(w) };
            wt.wakeup();
            // drop the handler after the oneshot fire
            let _ = unsafe { Box::from_raw(h as *const EventHandler as *mut EventHandler) };
        }
        let h = Box::leak(Box::new(EventHandler::new(handler, p)));

        get_event_manager()
            .register_oneshot_timer(Duration::from_millis(i), h)
            .map_err(|e| runtime_error!("{}", e.to_string()))?;

        Ok(CallResult::Yield)
    }

    #[native]
    fn sort(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let a = args[0].get_array()?;
        let mut ret = a.clone();
        ret.iter().for_each(|v| { v.get(); });
        ret.sort_by(|a, b| {
            if *a == *b {
                return Ordering::Equal;
            }

            let call = |op: fn(Value, &[Value]) -> YsResult<CallResult>| -> Option<bool> {
                let r = op(*a, &[*b]).unwrap();
                if let CallResult::Return(r) = r {
                    if r.unwrap().get_bool().unwrap() {
                        return Some(true);
                    }
                }
                return None;
            };
            if let Some(lt) = a.get_obj_type().unwrap().operators.lt {
                if let Some(b) = call(lt) {
                    if b {
                        return Ordering::Less;
                    }
                }
            }
            if let Some(eq) = a.get_obj_type().unwrap().operators.eq {
                if let Some(b) = call(eq) {
                    if b {
                        return Ordering::Equal;
                    }
                }
            }
            return Ordering::Greater
        });

        Ok(CallResult::Return(Some(Value::array(ret))))
    }
}
