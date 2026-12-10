use ys_macros::native_module;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};


use crate::{
    argument_error, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value, YsResult, check_args}, vm::YsVM,
};

struct Math;

#[native_module]
impl Math {

    // #[native]
    // fn sin(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
    //     check_args(args, 1)?;
    //     let i = args[0];
    //     let f = if i.is_int() { 
    //         i.get_int()? as f64 
    //     } else if i.is_float() {
    //         i.get_float()?
    //     } else {
    //         return Err(argument_error!("sin() expected a number"));
    //     };
    //     let v = f.sin();
    //     Ok(CallResult::Return(Some(v)))
    // }

}
