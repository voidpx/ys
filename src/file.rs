use std::{collections::HashMap, fs::{self, File}, io::Read, sync::{Arc, LazyLock}};

use ys_macros::native_module;

use crate::{error::{YsError, YsErrorKind::{IllegalArgument, RuntimeError}}, module::*, native::{self, NATIVE_MODULE_INTERPRETER}, rt::{HeapObject, Value}, vm::{YsVM, cur_yr}, yr::{YrState::WAITING, YrWait}};


struct Fs;

#[native_module(fs)]
impl Fs {
    
    #[native]
    fn open(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(IllegalArgument, "open() requires a file path".to_string()))?;
        let path = f.get_string()?;
        let file = File::open(path).map_err(|e| YsError::with_kind_message(RuntimeError, e.to_string()))?;
        let v = Value::Integer(vm.heap.alloc_file(file) as i64);
        Ok(CallResult::Return(Some(v)))
    }

    #[native]
    fn close(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(IllegalArgument, "close() requires a file object".to_string()))?;
        let fd = f.get_int()?;
        let _file = vm.heap.get_file(fd as usize)?;
        
        Ok(CallResult::Return(None))
    }

    #[native("readAsString")]
    fn read_as_string(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(IllegalArgument, "readAsString() requires a file object".to_string()))?;
        let fd = f.get_int()?;
        let file = vm.heap.get_file(fd as usize)?;
        let mut s = String::new();
        file.read_to_string(&mut s).map_err(|e| YsError::with_kind_message(RuntimeError, e.to_string()))?;
        let ret = Value::StringRef(vm.heap.alloc_string(s));
        Ok(CallResult::Return(Some(ret)))
    }
}