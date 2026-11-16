use ys_macros::native_module;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};


use crate::{
    argument_error, error::{
        YsError,
        YsErrorKind::{RuntimeError},
    }, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value}, vm::YsVM,
};

struct Math;

#[native_module(math)]
impl Math {
    // #[native]
    // fn max(_: Arc<YsVM>, args: &[Value]) -> Result<CallResult, YsError> {
        
    //     Ok(CallResult::Return(Some(v)))
    // }

}
