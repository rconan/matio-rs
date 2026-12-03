//! Owned representation of MATLAB variables

use super::{Error, Result};
use std::fmt;

/// MATLAB array class
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Cell,
    Struct,
    Object,
    Char,
    Sparse,
    Double,
    Single,
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Int64,
    UInt64,
    Function,
    Opaque,
    Unknown(u8),
}

impl Class {
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Cell,
            2 => Self::Struct,
            3 => Self::Object,
            4 => Self::Char,
            5 => Self::Sparse,
            6 => Self::Double,
            7 => Self::Single,
            8 => Self::Int8,
            9 => Self::UInt8,
            10 => Self::Int16,
            11 => Self::UInt16,
            12 => Self::Int32,
            13 => Self::UInt32,
            14 => Self::Int64,
            15 => Self::UInt64,
            16 => Self::Function,
            17 => Self::Opaque,
            c => Self::Unknown(c),
        }
    }
}

impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Cell => "cell",
            Self::Struct => "struct",
            Self::Object => "object",
            Self::Char => "char",
            Self::Sparse => "sparse",
            Self::Double => "double",
            Self::Single => "single",
            Self::Int8 => "int8",
            Self::UInt8 => "uint8",
            Self::Int16 => "int16",
            Self::UInt16 => "uint16",
            Self::Int32 => "int32",
            Self::UInt32 => "uint32",
            Self::Int64 => "int64",
            Self::UInt64 => "uint64",
            Self::Function => "function_handle",
            Self::Opaque => "opaque",
            Self::Unknown(c) => return write!(f, "unknown class {c}"),
        };
        f.write_str(s)
    }
}

/// Numeric array data, in column-major order
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Double(Vec<f64>),
    Single(Vec<f32>),
    Int8(Vec<i8>),
    UInt8(Vec<u8>),
    Int16(Vec<i16>),
    UInt16(Vec<u16>),
    Int32(Vec<i32>),
    UInt32(Vec<u32>),
    Int64(Vec<i64>),
    UInt64(Vec<u64>),
}

macro_rules! data_dispatch {
    ($self:expr, $v:ident => $e:expr) => {
        match $self {
            Data::Double($v) => $e,
            Data::Single($v) => $e,
            Data::Int8($v) => $e,
            Data::UInt8($v) => $e,
            Data::Int16($v) => $e,
            Data::UInt16($v) => $e,
            Data::Int32($v) => $e,
            Data::UInt32($v) => $e,
            Data::Int64($v) => $e,
            Data::UInt64($v) => $e,
        }
    };
}

impl Data {
    /// Number of elements
    pub fn len(&self) -> usize {
        data_dispatch!(self, v => v.len())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// MATLAB class of the data
    pub fn class(&self) -> Class {
        match self {
            Data::Double(_) => Class::Double,
            Data::Single(_) => Class::Single,
            Data::Int8(_) => Class::Int8,
            Data::UInt8(_) => Class::UInt8,
            Data::Int16(_) => Class::Int16,
            Data::UInt16(_) => Class::UInt16,
            Data::Int32(_) => Class::Int32,
            Data::UInt32(_) => Class::UInt32,
            Data::Int64(_) => Class::Int64,
            Data::UInt64(_) => Class::UInt64,
        }
    }
}

/// Numeric (or logical) N-dimensional array
#[derive(Debug, Clone, PartialEq)]
pub struct Numeric {
    pub(crate) dims: Vec<usize>,
    pub(crate) real: Data,
    pub(crate) imag: Option<Data>,
    pub(crate) logical: bool,
}

impl Numeric {
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    pub fn class(&self) -> Class {
        self.real.class()
    }
    /// Real part, column-major
    pub fn real(&self) -> &Data {
        &self.real
    }
    /// Imaginary part, column-major, if the array is complex
    pub fn imag(&self) -> Option<&Data> {
        self.imag.as_ref()
    }
    pub fn is_complex(&self) -> bool {
        self.imag.is_some()
    }
    /// `true` for MATLAB `logical` arrays (stored as `uint8`)
    pub fn is_logical(&self) -> bool {
        self.logical
    }
}

/// Character array
#[derive(Debug, Clone, PartialEq)]
pub struct Char {
    pub(crate) dims: Vec<usize>,
    pub(crate) chars: Vec<char>,
}

impl Char {
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    /// Characters, column-major
    pub fn chars(&self) -> &[char] {
        &self.chars
    }
    /// Converts a row (or empty) char array into a [String]
    pub fn to_row_string(&self) -> Result<String> {
        if self.dims.len() == 2 && self.dims[0] <= 1 || self.chars.is_empty() {
            Ok(self.chars.iter().collect())
        } else {
            Err(Error::Shape(self.dims.clone()))
        }
    }
    /// Splits a 2-D char matrix into one [String] per row
    pub fn rows(&self) -> Result<Vec<String>> {
        if self.dims.len() != 2 {
            return Err(Error::Rank(self.dims.len()));
        }
        let (nrows, ncols) = (self.dims[0], self.dims[1]);
        if nrows * ncols != self.chars.len() {
            // e.g. UTF-8 data written with byte-length dimensions
            return self.to_row_string().map(|s| vec![s]);
        }
        Ok((0..nrows)
            .map(|i| (0..ncols).map(|j| self.chars[i + j * nrows]).collect())
            .collect())
    }
}

/// Cell array
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub(crate) dims: Vec<usize>,
    pub(crate) cells: Vec<Value>,
}

impl Cell {
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    /// Cells, column-major
    pub fn cells(&self) -> &[Value] {
        &self.cells
    }
    pub fn get(&self, index: usize) -> Option<&Value> {
        self.cells.get(index)
    }
}

/// Structure array
#[derive(Debug, Clone, PartialEq)]
pub struct Struct {
    pub(crate) dims: Vec<usize>,
    pub(crate) fields: Vec<String>,
    /// element-major: `values[i * fields.len() + f]`
    pub(crate) values: Vec<Value>,
}

impl Struct {
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    /// Field names
    pub fn fields(&self) -> &[String] {
        &self.fields
    }
    /// Number of elements of the structure array
    pub fn len(&self) -> usize {
        self.dims.iter().product()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Value of field `name` of the structure element `index`
    pub fn get(&self, index: usize, name: &str) -> Option<&Value> {
        let f = self.fields.iter().position(|n| n == name)?;
        self.values.get(index * self.fields.len() + f)
    }
    /// Values of field `name` for every element of the structure array
    pub fn field(&self, name: &str) -> Result<Vec<&Value>> {
        let f = self
            .fields
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| Error::FieldNotFound(name.into()))?;
        Ok(self
            .values
            .iter()
            .skip(f)
            .step_by(self.fields.len())
            .collect())
    }
}

/// A MATLAB variable
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Numeric(Numeric),
    Char(Char),
    Cell(Cell),
    Struct(Struct),
    /// A class this reader does not decode yet (sparse, objects, function handles, ...)
    Unsupported { class: Class, dims: Vec<usize> },
}

impl Value {
    pub fn dims(&self) -> &[usize] {
        match self {
            Value::Numeric(v) => &v.dims,
            Value::Char(v) => &v.dims,
            Value::Cell(v) => &v.dims,
            Value::Struct(v) => &v.dims,
            Value::Unsupported { dims, .. } => dims,
        }
    }
    /// Number of dimensions
    pub fn rank(&self) -> usize {
        self.dims().len()
    }
    /// Number of elements
    pub fn len(&self) -> usize {
        self.dims().iter().product()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn class(&self) -> Class {
        match self {
            Value::Numeric(v) => v.class(),
            Value::Char(_) => Class::Char,
            Value::Cell(_) => Class::Cell,
            Value::Struct(_) => Class::Struct,
            Value::Unsupported { class, .. } => *class,
        }
    }
    pub fn as_numeric(&self) -> Option<&Numeric> {
        match self {
            Value::Numeric(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_char(&self) -> Option<&Char> {
        match self {
            Value::Char(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_cell(&self) -> Option<&Cell> {
        match self {
            Value::Cell(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_struct(&self) -> Option<&Struct> {
        match self {
            Value::Struct(v) => Some(v),
            _ => None,
        }
    }
    /// Values of field `name` for every element of a structure array
    pub fn field(&self, name: &str) -> Result<Vec<&Value>> {
        self.as_struct()
            .ok_or_else(|| Error::TypeMismatch {
                expected: Class::Struct.to_string(),
                found: self.class().to_string(),
            })?
            .field(name)
    }
}
