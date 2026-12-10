use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};
use ys_macros::native_module;

use crate::{
    argument_error,
    module::*,
    native::NATIVE_MODULE_INTERPRETER,
    rt::{CallResult, VT_ARRAY, VT_OBJECT, VT_STR, VT_STRING, Value, YsResult, check_least_args},
    vm::YsVM,
};

pub struct Json;

#[native_module]
impl Json {
    fn from_json(v: &serde_json::Value) -> YsResult<Value> {
        let v = if v.is_null() {
            Value::null()
        } else if v.is_i64() {
            Value::int(v.as_i64().unwrap())
        } else if v.is_u64() {
            Value::int(v.as_i64().ok_or_else(|| {
                argument_error!("Value can't be represented as i64: {}", v.as_u64().unwrap())
            })?)
        } else if v.is_f64() {
            Value::float(v.as_f64().unwrap())
        } else if v.is_boolean() {
            Value::bool(v.as_bool().unwrap())
        } else if v.is_string() {
            Value::string(v.as_str().unwrap().to_string())
        } else if v.is_array() {
            let a = v.as_array().unwrap();
            let mut vec = Vec::with_capacity(a.len());
            for v in a {
                vec.push(Self::from_json(v)?);
            }
            Value::array(vec)
        } else if v.is_object() {
            let o = v.as_object().unwrap();
            let mut m = HashMap::new();
            for (k, v) in o.iter() {
                m.insert(k.clone(), Self::from_json(v)?);
            }
            Value::object(m)
        } else {
            return Err(argument_error!("Invalid json type: {}", v.to_string()));
        };

        Ok(v)
    }

    fn to_json(v: Value) -> YsResult<serde_json::Value> {
        let v = if v.is_null() {
            serde_json::Value::Null
        } else if v.is_int() {
            serde_json::Value::from(v.get_int()?)
        } else if v.is_float() {
            serde_json::Value::from(v.get_float()?)
        } else if v.is_bool() {
            serde_json::Value::Bool(v.get_bool()?)
        } else if v.is(VT_STRING) || v.is(VT_STR) {
            serde_json::Value::String(v.get_str()?.to_string())
        } else if v.is(VT_ARRAY) {
            let arr = v.get_array()?;
            let mut vec = Vec::with_capacity(arr.len());
            for a in arr {
                vec.push(Self::to_json(*a)?);
            }
            serde_json::Value::Array(vec)
        } else if v.is(VT_OBJECT) {
            let o = v.get_object()?;
            let mut m = serde_json::Map::new();
            for (k, v) in o.iter() {
                m.insert(k.clone(), Self::to_json(*v)?);
            }
            serde_json::Value::Object(m)
        } else {
            return Err(argument_error!("Invalid value to convert to json: {}", v));
        };
        Ok(v)
    }

    #[native]
    fn parse(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let s = args[0].get_str()?;
        let json: serde_json::Value =
            serde_json::from_str(s).map_err(|e| argument_error!("{}", e.to_string()))?;
        let v = Self::from_json(&json)?;

        Ok(CallResult::Return(Some(v)))
    }

    #[native("toJson")]
    fn to_json_string(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let v = Self::to_json(args[0])?;
        let s = Value::string(v.to_string());
        Ok(CallResult::Return(Some(s)))
    }
}
