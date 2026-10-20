use std::{collections::HashMap, sync::{Arc, LazyLock}, time::Duration};

use ys_macros::native_module;

use crate::{error::{YsError, YsErrorKind::IllegalArgument}, event::{EventManager, 
    get_event_manager}, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, VT_STRING, Value, YsResult, check_args}, vm::{YsVM, cur_yr}, yr::YrWait};

struct Builtin;

#[native_module(builtin)]
impl Builtin {

    #[native("type")]
    fn get_type(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let t = args[0].get_obj_type()?;
        let v = Value::ys_type(t);
        Ok(CallResult::Return(Some(v)))
    }
    
    #[native]
    fn print(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let parts: Vec<String> = args.iter().map(|a| {    
            if a.is(VT_STRING) {
                a.get_string().unwrap().to_string()
            } else {
                a.format(&vm.heap)
            }
        
        }).collect();
        println!("{}", parts.join(" "));
        Ok(CallResult::Return(None))
    }
    
    #[native]
    fn gc(_: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
    
        Ok(CallResult::Return(None))
    }
    
    #[native]
    fn print_vm_dump(vm: Arc<YsVM>, _args: &[Value]) -> Result<CallResult, YsError> {
        println!("\n================ VM STATE ================");
        println!("Number of workers:    {}", vm.workers.read().unwrap().len());
            println!("Number of Y routines: {}", vm.ys_routines.do_read(|m| m.len()));
            
            println!("Number of heap objects: {}", vm.heap.len());

            // let heap = &vm.heap;
            // let objects = unsafe {&*heap.objects.get()};
            // let free_list = unsafe {&*heap.free_list.get()};
            
            // println!("\n[Heap Objects] (active={}):", objects.len() - free_list.len());
            // let mut active_count = 0;
            // for (idx, obj) in objects.iter().enumerate() {
            //     match obj {
            //         HeapObject::Free => {}
            //         // HeapObject::String(s) => {
            //         //     println!("  Heap[{}] String: \"{}\"", idx, s);
            //         //     active_count += 1;
            //         // }
            //         HeapObject::Object(o) => {
            //             let  t = o.get_type();
            //             // let mut parts = Vec::new();
            //             // for (k, v) in o {
            //             //     parts.push(format!("\"{}\": {}", k, v.format(&vm.heap)));
            //             // }
            //             // parts.sort();
            //             println!("  Heap[{}] Object: {}", idx, t.name());
            //             active_count += 1;
            //         }
            //         // HeapObject::ByteArray(bytes) => {
            //         //     println!("  Heap[{}] ByteArray: <{} bytes>", idx, bytes.len());
            //         //     active_count += 1;
            //         // }
            //         // HeapObject::Closure(closure) => {
            //         //     println!("  Heap[{}] Closure: captures={}", idx, closure.upvalues.len());
            //         //     active_count += 1;
            //         // }
            //         _ => {
            //             println!("  Heap[{}] Other: {:?}", idx, obj);
            //             active_count += 1;
            //         }
            //     }
            // }
            // if active_count == 0 {
            //     println!("  (none)");
            // }
            println!("================================================\n");

        Ok(CallResult::Return(None))
    }

    #[native(ByteArray)]
    fn new_byte_array(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let b: Vec<u8>;
        if args.len() < 1 {
            b = Vec::new();
        } else {
            let n = args[0].get_int()?;
            if n <= 0 {
                return Err(YsError::with_kind_message(IllegalArgument, "ByteArray(len): len must be > 0".to_string()));
            }
            b = Vec::with_capacity(n as usize);
        }
        Ok(CallResult::Return(Some(Value::byte_array(b))))
    }

    #[native]
    fn sleep(_: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let r = cur_yr().ok_or(YsError::with_kind_message(crate::error::YsErrorKind::RuntimeError, 
            "sleep() called outside a Y routine".to_string()))?;
        if args.len() < 1 {
            return Err(YsError::with_kind_message(crate::error::YsErrorKind::RuntimeError, 
            "sleep() required a time duration".to_string()));
        }
        let i = args[0].get_int()? as u64;
        if i == 0 {
            return Ok(CallResult::Return(None));
        }
        let w = r.wait();
        let p = Box::leak(Box::new(w)) as *const YrWait as *const ();
        get_event_manager().register_oneshot_timer(Duration::from_millis(i), p, |e| {
            let w = e.data as *const YrWait as *mut YrWait;
            
            let wt = unsafe {
                Box::from_raw(w)   
            };
            wt.wakeup();
        }).map_err(|e| YsError::with_kind_message(crate::error::YsErrorKind::RuntimeError, e.to_string()))?;

        // vm.ev_mgr.register_oneshot_timer(Duration::from_millis(i), std::ptr::null(), |e| {
            
        // });
        Ok(CallResult::Yield)
    }
}
