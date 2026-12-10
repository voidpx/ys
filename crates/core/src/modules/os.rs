use std::{
    collections::HashMap, ffi::{CString, c_char}, sync::{Arc, LazyLock},
};

use ys_macros::native_module;

use crate::{
    module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value, YsResult, check_args, check_least_args}, runtime_error, vm::YsVM,
};

pub struct OS;

#[native_module]
impl OS {
    fn exec<F>(_: Arc<YsVM>, args: &[Value], f: F) -> YsResult<CallResult>
    where
        F: FnOnce(*const c_char, *const *const c_char) -> i32,
    {
        check_least_args(args, 1)?;
        let path = args[0].get_str()?;
        let mut v = Vec::with_capacity(args.len() - 1);
        for i in 0..args.len() {
            v.push(CString::new(args[i].get_str()?).unwrap().as_ptr());
        }
        v.push(std::ptr::null());
        let argv: &[*const c_char] = &v;

        let _r = f(CString::new(path).unwrap().as_ptr(), argv.as_ptr());
        let e = std::io::Error::last_os_error();
        
        Err(runtime_error!("Error executing '{}': {}", path, e.to_string()))
    }

    #[native]
    fn execv(vm: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        Self::exec(vm, args, |p, a| {
            unsafe { libc::execv(p, a) }
        })
    }

    #[native]
    fn execvp(vm: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        Self::exec(vm, args, |p, a| {
            unsafe { libc::execvp(p, a) }
        })
    }

    #[native]
    fn cmd(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        use std::process::Command;
        let path = args[0].get_str()?;
        let mut cmd = Command::new(path);
        for i in 1.. args.len() {
            cmd.arg(args[i].get_str()?);
        }
        cmd.spawn().map_err(|e| runtime_error!("{}", e.to_string()))?;

        Ok(CallResult::Return(None))
    }

    #[native]
    fn cd(vm: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 1)?;
        let path = args[0].get_str()?;
        
        let p = CString::new(path).unwrap();

        let ret = unsafe {
            libc::chdir(p.as_ptr())
        };

        if ret != 0 {
            let e = std::io::Error::last_os_error();
            return Err(runtime_error!("Error chdir to '{}': {}", path, e.to_string()));
        }
        Self::cwd(vm, args)
    }

    #[native]
    fn cwd(_: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let d = std::env::current_dir().map_err(|e| runtime_error!("{}", e.to_string()))?;
        let s = d.to_string_lossy().to_string();
        Ok(CallResult::Return(Some(Value::string(s))))
    }
}
