use ys_macros::native_module;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};


use crate::{
    argument_error, error::{
        YsError, YsErrorKind::RuntimeError,
    }, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value, check_args}, vm::YsVM,
};

struct Math;

#[native_module(math)]
impl Math {

    #[native]
    fn sum(_: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        check_args(args, 1)?;
        let i = args[0];
        
        Ok(CallResult::Return(Some(v)))
    }

}
