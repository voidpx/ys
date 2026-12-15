use std::{
    collections::HashMap, sync::{Arc, LazyLock}, time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::Local;
use ys_macros::native_module;

use crate::{
    module::{ExFunction, ExModule}, native::NATIVE_MODULE_INTERPRETER, rt::{CallResult, Value, YsResult}, runtime_error, vm::YsVM
   
};

pub struct Time;

#[native_module]
impl Time {

    fn since_unix_epoch() -> YsResult<Duration> {
        let n = SystemTime::now();
        let e = n.duration_since(UNIX_EPOCH);
        let d = e.map_err(|e| runtime_error!("{}", e.to_string()))?;
        Ok(d)
    }

    #[native]
    fn now(_: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let d = Self::since_unix_epoch()?;
        let diff = d.as_millis() as i64;
        Ok(CallResult::Return(Some(Value::int(diff))))
    }

    #[native("nowNs")]
    fn now_ns(_: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let d = Self::since_unix_epoch()?;
        let diff = d.as_nanos() as i64;
        Ok(CallResult::Return(Some(Value::int(diff))))
    }

    #[native("date")]
    fn date(_: Arc<YsVM>, _args: &[Value]) -> YsResult<CallResult> {
        let s = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        Ok(CallResult::Return(Some(Value::string(s))))
    }

}
