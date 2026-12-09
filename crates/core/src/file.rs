use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    sync::{Arc, LazyLock},
};

use ys_macros::{native_module, ys_type};

use crate::{
    argument_error, io_error,
    module::*,
    native::NATIVE_MODULE_INTERPRETER,
    rt::{
        CallResult, VT_BYTEARRAY, VT_OPAQUE, VT_STR, VT_STRING, Value, YsObject, YsObjectType,
        YsResult, check_args,
    },
    runtime_error,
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
}

#[ys_type(YsFile, "File")]
impl FileType {
    #[method("isClosed")]
    fn is_closed(file: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = file.get_heap_obj::<YsFile>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(f.file.is_none()))))
    }

    #[method]
    fn close(file: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = file.get_heap_obj::<YsFile>()?.get_object();
        if let Some(_) = f.file.take() {
            // close
        }

        Ok(CallResult::Return(None))
    }

    #[method("readAsString")]
    fn read_as_string(file: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = file.get_heap_obj::<YsFile>()?.get_object();
        if f.file.is_none() {
            return Err(runtime_error!("Trying to read from a closed file"));
        }
        let mut s = String::new();
        f.file
            .as_ref()
            .unwrap()
            .read_to_string(&mut s)
            .map_err(|e| runtime_error!("{}", e.to_string()))?;
        let ret = Value::string(s);
        Ok(CallResult::Return(Some(ret)))
    }

    #[destructor]
    fn drop(o: &mut YsObject<YsFile>) -> usize {
        let file = o.get_object();
        file.file.take();
        let b = unsafe { Box::from_raw(o as *mut YsObject<YsFile>) };
        size_of_val(&*b)
    }
}

pub struct Fs;

#[native_module]
impl Fs {
    #[native]
    fn open(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let f = *args
            .iter()
            .next()
            .ok_or_else(|| argument_error!("open() requires a file path",))?;
        let path = f.get_str()?;
        let file = File::open(path).map_err(|e| runtime_error!("{}", e.to_string()))?;
        let ys_file = YsFile::new(file);
        let v = Value::new_heap_obj(ys_file, *FILETYPE);
        Ok(CallResult::Return(Some(v)))
    }

    #[native("readAll")]
    fn read_all(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let f = *args
            .iter()
            .next()
            .ok_or_else(|| argument_error!("readAll() requires a file path",))?;
        let path = f.get_str()?;
        let bytes = fs::read(path).map_err(|e| io_error!("{}", e.to_string()))?;
        let ret = Value::byte_array(bytes);
        Ok(CallResult::Return(Some(ret)))
    }

    #[native("readAsString")]
    fn read_as_string(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        let f = *args
            .iter()
            .next()
            .ok_or_else(|| argument_error!("readAsString() requires a file path",))?;
        let path = f.get_str()?;
        let s = fs::read_to_string(path).map_err(|e| io_error!("{}", e.to_string()))?;
        let ret = Value::string(s);
        Ok(CallResult::Return(Some(ret)))
    }

    #[native]
    fn write(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_args(args, 2)?;
        let path = args[0].get_str()?;
        if args[1].is(VT_STR) || args[1].is(VT_STRING) {
            fs::write(path, args[1].get_str()?).map_err(|e| io_error!("{}", e.to_string()))?;
        } else if args[1].is(VT_BYTEARRAY) {
            fs::write(path, args[1].get_byte_array()?)
                .map_err(|e| io_error!("{}", e.to_string()))?;
        } else {
            return Err(argument_error!(
                "Invalid data to write to file: {:?}",
                args[1]
            ));
        }
        Ok(CallResult::Return(None))
    }
}
