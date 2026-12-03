//! Conversions from [Value] into Rust types

use super::value::{Class, Data, Sparse, Value};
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

/// A row char array
impl TryFrom<&Value> for String {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        value
            .as_char()
            .ok_or_else(|| mismatch(Class::Char, value.class()))?
            .to_row_string()
    }
}

/// A cell array of row char arrays, or the rows of a char matrix
impl TryFrom<&Value> for Vec<String> {
    type Error = Error;
    fn try_from(value: &Value) -> Result<Self> {
        match value {
            Value::Cell(c) => c.cells().iter().map(String::try_from).collect(),
            Value::Char(c) => c.rows(),
            v => Err(mismatch("cell of char", v.class())),
        }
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
