//! Conversions from [Value] into Rust types

use super::value::{Class, Data, DateTime, Sparse, StringArray, Table, Value};
use super::{Error, Result};

fn mismatch(expected: impl ToString, found: impl ToString) -> Error {
    Error::TypeMismatch {
        expected: expected.to_string(),
        found: found.to_string(),
    }
}

macro_rules! numeric {
    ( $( $t:ty => $v:ident ),+ ) => {
        $(
        impl<'v> TryFrom<&'v Value> for &'v [$t] {
            type Error = Error;
            fn try_from(value: &'v Value) -> Result<Self> {
                match value {
                    Value::Numeric(n) if n.is_complex() => {
                        Err(mismatch(concat!("real ", stringify!($t)), "complex array"))
                    }
                    Value::Numeric(n) => match n.real() {
                        Data::$v(x) => Ok(x.as_slice()),
                        d => Err(mismatch(Class::$v, d.class())),
                    },
                    v => Err(mismatch(Class::$v, v.class())),
                }
            }
        }

        impl TryFrom<&Value> for $t {
            type Error = Error;
            fn try_from(value: &Value) -> Result<Self> {
                match <&[$t]>::try_from(value)? {
                    [x] => Ok(*x),
                    x => Err(Error::Scalar(x.len())),
                }
            }
        }

        impl TryFrom<&Value> for Vec<$t> {
            type Error = Error;
            fn try_from(value: &Value) -> Result<Self> {
                <&[$t]>::try_from(value).map(|x| x.to_vec())
            }
        }

        #[cfg(feature = "nalgebra")]
        impl TryFrom<&Value> for nalgebra::DMatrix<$t> {
            type Error = Error;
            fn try_from(value: &Value) -> Result<Self> {
                let data = <&[$t]>::try_from(value)?;
                match value.dims() {
                    &[nrows, ncols] => Ok(nalgebra::DMatrix::from_column_slice(nrows, ncols, data)),
                    dims => Err(Error::Rank(dims.len())),
                }
            }
        }

        #[cfg(feature = "faer")]
        impl TryFrom<&Value> for faer::mat::Mat<$t> {
            type Error = Error;
            fn try_from(value: &Value) -> Result<Self> {
                let data = <&[$t]>::try_from(value)?;
                match value.dims() {
                    &[nrows, ncols] => {
                        Ok(faer::MatRef::from_column_major_slice(data, nrows, ncols).cloned())
                    }
                    dims => Err(Error::Rank(dims.len())),
                }
            }
        }
        )+
    };
}

numeric! {
    f64 => Double,
    f32 => Single,
    i8 => Int8,
    u8 => UInt8,
    i16 => Int16,
    u16 => UInt16,
    i32 => Int32,
    u32 => UInt32,
    i64 => Int64,
    u64 => UInt64
}

/// The elements of a string array, which must not be `<missing>`
fn strings(s: &StringArray) -> Result<Vec<String>> {
    s.strings()
        .iter()
        .map(|s| s.clone().ok_or_else(|| mismatch("a string", "<missing>")))
        .collect()
}

/// A row char array, or a 1x1 string
impl TryFrom<&Value> for String {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        match value {
            Value::Char(c) => c.to_row_string(),
            Value::String(s) => match strings(s)?.as_mut_slice() {
                [s] => Ok(std::mem::take(s)),
                x => Err(Error::Scalar(x.len())),
            },
            v => Err(mismatch(Class::Char, v.class())),
        }
    }
}

/// A cell array of row char arrays or strings, the rows of a char matrix, or a string array
impl TryFrom<&Value> for Vec<String> {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        match value {
            Value::Cell(c) => c.cells().iter().map(String::try_from).collect(),
            Value::Char(c) => c.rows(),
            Value::String(s) => strings(s),
            v => Err(mismatch("cell of char", v.class())),
        }
    }
}

/// A string array
impl TryFrom<&Value> for StringArray {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        value
            .as_string()
            .cloned()
            .ok_or_else(|| mismatch(Class::String, value.class()))
    }
}

/// A sparse array
impl TryFrom<&Value> for Sparse {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        value
            .as_sparse()
            .cloned()
            .ok_or_else(|| mismatch(Class::Sparse, value.class()))
    }
}

/// A table
impl TryFrom<&Value> for Table {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        value
            .as_table()
            .cloned()
            .ok_or_else(|| mismatch(Class::Table, value.class()))
    }
}

/// A datetime array
impl TryFrom<&Value> for DateTime {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        value
            .as_datetime()
            .cloned()
            .ok_or_else(|| mismatch(Class::DateTime, value.class()))
    }
}
