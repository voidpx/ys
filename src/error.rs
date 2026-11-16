use std::{cell::Cell, ops::Deref};

use crate::{
    rt::{CallStack, StackFrame, StackTrace, Value, YsResult},
    vm::{cur_vm, cur_yr},
};

#[macro_export]
macro_rules! argument_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::IllegalArgument, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! type_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::TypeError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! vm_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::VMError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! runtime_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::RuntimeError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! compile_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::CompileError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! reference_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::ReferenceError, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! division_by_zero_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::DivisionByZero, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! stack_underflow_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::StackUnderflow, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! index_out_of_bounds_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::IndexOutOfBounds, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! endofiter_error {
    ($($arg:tt)*) => {
        crate::error::YsError::with_kind_message(crate::error::YsErrorKind::EndOfIterator, format!($($arg)*))
    };
}

#[macro_export]
macro_rules! custom_error {
    ($kind:expr, $($arg:tt)*) => {
        crate::error::YsError::with_kind_message(
            crate::error::YsErrorKind::CustomError($kind),
            format!($($arg)*),
        )
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YsErrorKind {
    CompileError,
    RuntimeError,
    VMError,
    TypeError,
    ReferenceError,
    DivisionByZero,
    StackUnderflow,
    IndexOutOfBounds,
    IllegalArgument,
    NullPointer,
    EndOfIterator,
    CustomError(String),
}

impl From<&str> for YsErrorKind {
    fn from(value: &str) -> Self {
        match value {
            "CompileError" => Self::CompileError,
            "RuntimeError" => Self::RuntimeError,
            "VMError" => Self::VMError,
            "TypeError" => Self::TypeError,
            "ReferenceError" => Self::ReferenceError,
            "DivisionByZero" => Self::DivisionByZero,
            "StackUnderflow" => Self::StackUnderflow,
            "IndexOutOfBounds" => Self::IndexOutOfBounds,
            "IllegalArgument" => Self::IllegalArgument,
            "NullPointer" => Self::NullPointer,
            "EndOfIterator" => Self::EndOfIterator,
            _ => Self::CustomError(value.to_string()),
        }
    }
}

impl Deref for YsErrorKind {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::CompileError => "CompileError",
            Self::RuntimeError => "RuntimeError",
            Self::VMError => "VMError",
            Self::TypeError => "TypeError",
            Self::ReferenceError => "ReferenceError",
            Self::DivisionByZero => "DivisionByZero",
            Self::StackUnderflow => "StackUnderflow",
            Self::IndexOutOfBounds => "IndexOutOfBounds",
            Self::IllegalArgument => "IllegalArgument",
            Self::NullPointer => "NullPointer",
            Self::EndOfIterator => "EndOfIterator",
            Self::CustomError(s) => s.as_str(),
        }
    }
}

impl ToString for YsErrorKind {
    fn to_string(&self) -> String {
        (**self).to_owned()
    }
}

/// Ys runtime error
#[derive(Debug, Clone)]
pub struct YsError {
    pub kind: String,
    pub kind_value: Cell<Option<Value>>,
    pub message: Option<String>,
    pub message_value: Cell<Option<Value>>,
    pub cause: Value, // cause
    pub stack_trace: StackTrace,
    pub stack_trace_value: Cell<Option<Value>>,
}

impl YsError {
    pub fn with_kind(kind: YsErrorKind) -> Self {
        Self {
            kind: kind.to_string(),
            message: None,
            cause: Value::null(),
            stack_trace: cur_yr()
                .map(|r| r.stack_trace().unwrap_or_else(|_| StackTrace::new(vec![])))
                .unwrap_or_else(|| StackTrace::new(vec![])),
            kind_value: Cell::new(None),
            message_value: Cell::new(None),
            stack_trace_value: Cell::new(None),
        }
    }

    pub fn with_message(message: String) -> Self {
        Self {
            kind: YsErrorKind::RuntimeError.to_string(),
            message: Some(message),
            cause: Value::null(),
            stack_trace: cur_yr()
                .map(|r| r.stack_trace().unwrap_or_else(|_| StackTrace::new(vec![])))
                .unwrap_or_else(|| StackTrace::new(vec![])),
            kind_value: Cell::new(None),
            message_value: Cell::new(None),
            stack_trace_value: Cell::new(None),
        }
    }

    pub fn with_kind_message(kind: YsErrorKind, message: String) -> Self {
        Self {
            kind: kind.to_string(),
            message: Some(message),
            cause: Value::null(),
            stack_trace: cur_yr()
                .map(|r| r.stack_trace().unwrap_or_else(|_| StackTrace::new(vec![])))
                .unwrap_or_else(|| StackTrace::new(vec![])),
            kind_value: Cell::new(None),
            message_value: Cell::new(None),
            stack_trace_value: Cell::new(None),
        }
    }

    pub fn get_kind(&self) -> Value {
        if self.kind_value.get().is_none() {
            self.kind_value.set(Some(Value::string(self.kind.clone())));
        }
        self.kind_value.get().unwrap()
    }

    pub fn get_message(&self) -> Value {
        if self.message_value.get().is_none() {
            self.message_value.set(Some(
                self.message
                    .clone()
                    .map_or(Value::null(), |msg| Value::string(msg)),
            ));
        }
        self.message_value.get().unwrap()
    }

    pub fn get_cause(&self) -> Value {
        self.cause
    }

    pub fn get_stack_trace(&self) -> Value {
        if self.stack_trace_value.get().is_none() {
            self.stack_trace_value
                .set(Some(Value::string(self.stack_trace.format())));
        }
        self.stack_trace_value.get().unwrap()
    }
}

impl ToString for YsError {
    fn to_string(&self) -> String {
        format!(
            "{}: {}",
            self.kind.as_str(),
            self.message.as_ref().map(|s| s.as_str()).unwrap_or("")
        )
    }
}
