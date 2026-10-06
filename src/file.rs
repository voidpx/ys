use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    sync::{Arc, LazyLock},
};

use ys_macros::{native_module, ys_type};

use crate::{
    error::{
        YsError,
        YsErrorKind::{IllegalArgument, RuntimeError},
    },
    module::*,
    native::NATIVE_MODULE_INTERPRETER,
    rt::{CallResult, Value, YsObjectType},
    vm::YsVM,
};

#[derive(Debug)]
struct YsFile {
    file: Option<File>,
}

impl YsFile {
    pub fn new(file: File) -> Self {
        YsFile { file: Some(file) }
    }

    pub fn close(&mut self) {
        self.file = None;
    }
}

#[ys_type(YsFile, "String")]
impl FileType {

}

struct Fs;

#[native_module(fs)]
impl Fs {
    #[native]
    fn open(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(
            IllegalArgument,
            "open() requires a file path".to_string(),
        ))?;
        let path = f.get_string(&vm.heap)?;
        let file = File::open(path)
            .map_err(|e| YsError::with_kind_message(RuntimeError, e.to_string()))?;
        let ys_file = YsFile::new(file);
        let fo = FILETYPE.alloc_object(ys_file);
        let v = vm.heap.alloc_opaque_value(fo.move_to_raw());
        Ok(CallResult::Return(Some(v)))
    }

    #[native]
    fn close(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(
            IllegalArgument,
            "close() requires a file object".to_string(),
        ))?;
        let file = f.get_opaque(&vm.heap)?.get_as::<YsFile>();
        // let fd = f.get_opq?;
        file.file = None; // drop file

        Ok(CallResult::Return(None))
    }

    #[native("readAsString")]
    fn read_as_string(vm: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        let f = *args.iter().next().ok_or(YsError::with_kind_message(
            IllegalArgument,
            "readAsString() requires a file object".to_string(),
        ))?;
        let file = f.get_opaque(&vm.heap)?.get_as::<YsFile>();
        if file.file.is_none() {
            return Err(YsError::with_kind_message(
                RuntimeError,
                "file is closed".to_string(),
            ));
        }
        let mut s = String::new();
        file.file.as_ref().unwrap().read_to_string(&mut s)
            .map_err(|e| YsError::with_kind_message(RuntimeError, e.to_string()))?;
        let ret = Value::StringRef(vm.heap.alloc_string(s));
        Ok(CallResult::Return(Some(ret)))
    }
}
