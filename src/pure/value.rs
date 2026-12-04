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
    /// MATLAB `string` arrays (stored as opaque objects)
    String,
    /// MATLAB tables (stored as opaque objects)
    Table,
    /// MATLAB `datetime` arrays (stored as opaque objects)
    DateTime,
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
            Self::String => "string",
            Self::Table => "table",
            Self::DateTime => "datetime",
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
    Sparse(Sparse),
    String(StringArray),
    Table(Table),
    DateTime(DateTime),
    /// A class this reader does not decode yet (objects, function handles, ...)
    Unsupported {
        class: Class,
        dims: Vec<usize>,
    },
}

impl Value {
    pub fn dims(&self) -> &[usize] {
        match self {
            Value::Numeric(v) => &v.dims,
            Value::Char(v) => &v.dims,
            Value::Cell(v) => &v.dims,
            Value::Struct(v) => &v.dims,
            Value::Sparse(v) => &v.dims,
            Value::String(v) => &v.dims,
            Value::Table(v) => &v.dims,
            Value::DateTime(v) => &v.dims,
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
            Value::Sparse(_) => Class::Sparse,
            Value::String(_) => Class::String,
            Value::Table(_) => Class::Table,
            Value::DateTime(_) => Class::DateTime,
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
    pub fn as_sparse(&self) -> Option<&Sparse> {
        match self {
            Value::Sparse(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_string(&self) -> Option<&StringArray> {
        match self {
            Value::String(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Value::Table(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_datetime(&self) -> Option<&DateTime> {
        match self {
            Value::DateTime(v) => Some(v),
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

// ---------------------------------------------------------------------------
// Construction from Rust data

fn check_dims(dims: &[usize], len: usize) -> Result<()> {
    if dims.len() >= 2 && dims.iter().product::<usize>() == len {
        Ok(())
    } else {
        Err(Error::Dims {
            dims: dims.to_vec(),
            len,
        })
    }
}

macro_rules! data_from {
    ( $( $t:ty => $v:ident ),+ ) => {
        $(
        impl From<Vec<$t>> for Data {
            fn from(v: Vec<$t>) -> Self {
                Data::$v(v)
            }
        }
        impl From<&[$t]> for Data {
            fn from(v: &[$t]) -> Self {
                Data::$v(v.to_vec())
            }
        }
        /// Scalar
        impl From<$t> for Value {
            fn from(x: $t) -> Self {
                Numeric::row(vec![x]).into()
            }
        }
        /// Row vector
        impl From<Vec<$t>> for Value {
            fn from(x: Vec<$t>) -> Self {
                Numeric::row(x).into()
            }
        }
        /// Row vector
        impl From<&[$t]> for Value {
            fn from(x: &[$t]) -> Self {
                Numeric::row(x).into()
            }
        }
        /// Row vector
        impl From<&Vec<$t>> for Value {
            fn from(x: &Vec<$t>) -> Self {
                Numeric::row(x.as_slice()).into()
            }
        }
        #[cfg(feature = "nalgebra")]
        impl From<&nalgebra::DMatrix<$t>> for Value {
            fn from(m: &nalgebra::DMatrix<$t>) -> Self {
                // nalgebra storage is column-major, like MATLAB
                Numeric::new(vec![m.nrows(), m.ncols()], m.as_slice())
                    .expect("matrix dimensions match its data")
                    .into()
            }
        }
        #[cfg(feature = "faer")]
        impl From<&faer::mat::Mat<$t>> for Value {
            fn from(m: &faer::mat::Mat<$t>) -> Self {
                let data: Vec<$t> = (0..m.ncols())
                    .flat_map(|j| (0..m.nrows()).map(move |i| m[(i, j)]))
                    .collect();
                Numeric::new(vec![m.nrows(), m.ncols()], data)
                    .expect("matrix dimensions match its data")
                    .into()
            }
        }
        )+
    };
}

data_from! {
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

impl Numeric {
    /// Real N-dimensional array; `data` is column-major and `dims` has at least 2 entries
    pub fn new(dims: Vec<usize>, data: impl Into<Data>) -> Result<Self> {
        let real = data.into();
        check_dims(&dims, real.len())?;
        Ok(Self {
            dims,
            real,
            imag: None,
            logical: false,
        })
    }
    /// Real row vector `[1, n]`
    pub fn row(data: impl Into<Data>) -> Self {
        let real = data.into();
        Self {
            dims: vec![1, real.len()],
            real,
            imag: None,
            logical: false,
        }
    }
    /// Complex N-dimensional array; both parts must have the same class and length
    pub fn complex(dims: Vec<usize>, real: impl Into<Data>, imag: impl Into<Data>) -> Result<Self> {
        let (real, imag) = (real.into(), imag.into());
        if real.class() != imag.class() {
            return Err(Error::TypeMismatch {
                expected: real.class().to_string(),
                found: imag.class().to_string(),
            });
        }
        check_dims(&dims, real.len())?;
        check_dims(&dims, imag.len())?;
        Ok(Self {
            dims,
            real,
            imag: Some(imag),
            logical: false,
        })
    }
    /// MATLAB `logical` N-dimensional array
    pub fn logical(dims: Vec<usize>, data: &[bool]) -> Result<Self> {
        check_dims(&dims, data.len())?;
        Ok(Self {
            dims,
            real: Data::UInt8(data.iter().map(|&b| b as u8).collect()),
            imag: None,
            logical: true,
        })
    }
}

impl Char {
    /// Char row vector; MATLAB counts its length in UTF-16 code units
    pub fn new(s: &str) -> Self {
        Self {
            dims: vec![1, s.encode_utf16().count()],
            chars: s.chars().collect(),
        }
    }
}

impl Cell {
    /// Cell array; `cells` is column-major and `dims` has at least 2 entries
    pub fn new(dims: Vec<usize>, cells: Vec<Value>) -> Result<Self> {
        check_dims(&dims, cells.len())?;
        Ok(Self { dims, cells })
    }
    /// Cell row vector `[1, n]`
    pub fn row(cells: Vec<Value>) -> Self {
        Self {
            dims: vec![1, cells.len()],
            cells,
        }
    }
}

impl Struct {
    /// Scalar (1x1) structure from `(field name, value)` pairs
    pub fn from_fields<N, V, I>(fields: I) -> Result<Self>
    where
        I: IntoIterator<Item = (N, V)>,
        N: Into<String>,
        V: Into<Value>,
    {
        let (fields, values): (Vec<String>, Vec<Value>) = fields
            .into_iter()
            .map(|(n, v)| (n.into(), v.into()))
            .unzip();
        Self::array(vec![1, 1], fields, values)
    }
    /// Structure array; `values` is element-major: `values[i * fields.len() + f]`
    /// holds field `f` of the (column-major) element `i`
    pub fn array(dims: Vec<usize>, fields: Vec<String>, values: Vec<Value>) -> Result<Self> {
        for (i, f) in fields.iter().enumerate() {
            super::check_name(f)?;
            if fields[..i].contains(f) {
                return Err(Error::InvalidName(format!("duplicate field {f}")));
            }
        }
        let nel: usize = dims.iter().product();
        if dims.len() < 2 || values.len() != nel * fields.len() {
            return Err(Error::Dims {
                dims,
                len: values.len(),
            });
        }
        Ok(Self {
            dims,
            fields,
            values,
        })
    }
}

impl From<Numeric> for Value {
    fn from(v: Numeric) -> Self {
        Value::Numeric(v)
    }
}
impl From<Char> for Value {
    fn from(v: Char) -> Self {
        Value::Char(v)
    }
}
impl From<Cell> for Value {
    fn from(v: Cell) -> Self {
        Value::Cell(v)
    }
}
impl From<Struct> for Value {
    fn from(v: Struct) -> Self {
        Value::Struct(v)
    }
}
/// Logical scalar
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Numeric::logical(vec![1, 1], &[b]).unwrap().into()
    }
}
/// Logical row vector
impl From<&[bool]> for Value {
    fn from(b: &[bool]) -> Self {
        Numeric::logical(vec![1, b.len()], b).unwrap().into()
    }
}
/// Logical row vector
impl From<Vec<bool>> for Value {
    fn from(b: Vec<bool>) -> Self {
        Value::from(b.as_slice())
    }
}
/// Char row vector
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Char::new(s).into()
    }
}
/// Char row vector
impl From<String> for Value {
    fn from(s: String) -> Self {
        Char::new(&s).into()
    }
}
/// Char row vector
impl From<&String> for Value {
    fn from(s: &String) -> Self {
        Char::new(s).into()
    }
}
/// Cell row vector of char row vectors
impl From<&[&str]> for Value {
    fn from(s: &[&str]) -> Self {
        Cell::row(s.iter().map(|&s| s.into()).collect()).into()
    }
}
/// Cell row vector of char row vectors
impl From<Vec<&str>> for Value {
    fn from(s: Vec<&str>) -> Self {
        Value::from(s.as_slice())
    }
}
/// Cell row vector of char row vectors
impl From<Vec<String>> for Value {
    fn from(s: Vec<String>) -> Self {
        Cell::row(s.into_iter().map(Value::from).collect()).into()
    }
}
/// Cell row vector of char row vectors
impl From<&[String]> for Value {
    fn from(s: &[String]) -> Self {
        Cell::row(s.iter().map(Value::from).collect()).into()
    }
}

// ---------------------------------------------------------------------------
// Sparse arrays

/// 2-D sparse array in compressed sparse column (CSC) format, like MATLAB stores it
///
/// MATLAB sparse arrays are `double` (real or complex) or `logical`; logical values are
/// stored here as `1.0`. Within each column, row indices are strictly increasing.
#[derive(Debug, Clone, PartialEq)]
pub struct Sparse {
    pub(crate) dims: Vec<usize>,
    /// `col_ptrs[j]..col_ptrs[j + 1]` indexes the entries of column `j`
    pub(crate) col_ptrs: Vec<usize>,
    pub(crate) row_indices: Vec<usize>,
    pub(crate) real: Vec<f64>,
    pub(crate) imag: Option<Vec<f64>>,
    pub(crate) logical: bool,
}

impl Sparse {
    /// Real sparse array from `(row, column, value)` triplets (0-based)
    ///
    /// Like MATLAB's `sparse(i, j, v, m, n)`, values at the same position are summed and
    /// resulting zeros are dropped.
    pub fn new<I>(nrows: usize, ncols: usize, triplets: I) -> Result<Self>
    where
        I: IntoIterator<Item = (usize, usize, f64)>,
    {
        let (col_ptrs, row_indices, real, _) = compress(
            nrows,
            ncols,
            triplets.into_iter().map(|(i, j, v)| (i, j, v, 0.)),
        )?;
        Self::from_csc(nrows, ncols, col_ptrs, row_indices, real)
    }
    /// Complex sparse array from `(row, column, real, imaginary)` entries (0-based)
    ///
    /// Values at the same position are summed and resulting zeros are dropped.
    pub fn complex<I>(nrows: usize, ncols: usize, entries: I) -> Result<Self>
    where
        I: IntoIterator<Item = (usize, usize, f64, f64)>,
    {
        let (col_ptrs, row_indices, real, imag) = compress(nrows, ncols, entries)?;
        let mut sparse = Self::from_csc(nrows, ncols, col_ptrs, row_indices, real)?;
        sparse.imag = Some(imag);
        Ok(sparse)
    }
    /// Logical sparse array that is `true` at the given `(row, column)` positions (0-based)
    pub fn logical<I>(nrows: usize, ncols: usize, positions: I) -> Result<Self>
    where
        I: IntoIterator<Item = (usize, usize)>,
    {
        let (col_ptrs, row_indices, real, _) = compress(
            nrows,
            ncols,
            positions.into_iter().map(|(i, j)| (i, j, 1., 0.)),
        )?;
        let mut sparse = Self::from_csc(nrows, ncols, col_ptrs, row_indices, real)?;
        // repeated positions summed above are still just `true`
        sparse.real.iter_mut().for_each(|v| *v = 1.);
        sparse.logical = true;
        Ok(sparse)
    }
    /// Real sparse array from its CSC arrays (0-based), checked for consistency
    pub fn from_csc(
        nrows: usize,
        ncols: usize,
        col_ptrs: Vec<usize>,
        row_indices: Vec<usize>,
        values: Vec<f64>,
    ) -> Result<Self> {
        let invalid = |msg: String| Err(Error::Sparse(msg));
        if col_ptrs.len() != ncols + 1 || col_ptrs[0] != 0 {
            return invalid(format!(
                "expected {} column pointers starting at 0, found {:?}",
                ncols + 1,
                &col_ptrs[..col_ptrs.len().min(4)]
            ));
        }
        if col_ptrs.windows(2).any(|w| w[0] > w[1]) {
            return invalid("column pointers decrease".into());
        }
        let nnz = col_ptrs[ncols];
        if row_indices.len() != nnz || values.len() != nnz {
            return invalid(format!(
                "{nnz} entries, but {} row indices and {} values",
                row_indices.len(),
                values.len()
            ));
        }
        for j in 0..ncols {
            let rows = &row_indices[col_ptrs[j]..col_ptrs[j + 1]];
            if rows.iter().any(|&i| i >= nrows) || rows.windows(2).any(|w| w[0] >= w[1]) {
                return invalid(format!(
                    "column {j}: row indices must be increasing and below {nrows}"
                ));
            }
        }
        Ok(Self {
            dims: vec![nrows, ncols],
            col_ptrs,
            row_indices,
            real: values,
            imag: None,
            logical: false,
        })
    }
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    pub fn nrows(&self) -> usize {
        self.dims[0]
    }
    pub fn ncols(&self) -> usize {
        self.dims[1]
    }
    /// Number of stored (nonzero) entries
    pub fn nnz(&self) -> usize {
        self.row_indices.len()
    }
    /// CSC column pointers (`ncols + 1` entries)
    pub fn col_ptrs(&self) -> &[usize] {
        &self.col_ptrs
    }
    /// CSC row indices (0-based), one per stored entry
    pub fn row_indices(&self) -> &[usize] {
        &self.row_indices
    }
    /// Real parts of the stored entries (`1.0` for logical arrays)
    pub fn real(&self) -> &[f64] {
        &self.real
    }
    /// Imaginary parts of the stored entries, if the array is complex
    pub fn imag(&self) -> Option<&[f64]> {
        self.imag.as_deref()
    }
    pub fn is_complex(&self) -> bool {
        self.imag.is_some()
    }
    pub fn is_logical(&self) -> bool {
        self.logical
    }
    /// `(row, column, real value)` of the stored entries, column by column
    pub fn triplets(&self) -> impl Iterator<Item = (usize, usize, f64)> + '_ {
        (0..self.ncols()).flat_map(move |j| {
            (self.col_ptrs[j]..self.col_ptrs[j + 1])
                .map(move |k| (self.row_indices[k], j, self.real[k]))
        })
    }
    /// Dense column-major copy of the real part
    pub fn to_dense(&self) -> Vec<f64> {
        let mut dense = vec![0.; self.nrows() * self.ncols()];
        for (i, j, v) in self.triplets() {
            dense[i + j * self.nrows()] = v;
        }
        dense
    }
}

/// Sorts entries column-major, sums duplicates and drops zeros
#[allow(clippy::type_complexity)]
fn compress<I>(
    nrows: usize,
    ncols: usize,
    entries: I,
) -> Result<(Vec<usize>, Vec<usize>, Vec<f64>, Vec<f64>)>
where
    I: IntoIterator<Item = (usize, usize, f64, f64)>,
{
    let mut entries: Vec<_> = entries.into_iter().collect();
    if let Some(&(i, j, ..)) = entries.iter().find(|&&(i, j, ..)| i >= nrows || j >= ncols) {
        return Err(Error::Sparse(format!(
            "entry ({i}, {j}) is outside a {nrows}x{ncols} array"
        )));
    }
    entries.sort_by_key(|&(i, j, ..)| (j, i));
    let mut merged: Vec<(usize, usize, f64, f64)> = Vec::with_capacity(entries.len());
    for (i, j, re, im) in entries {
        match merged.last_mut() {
            Some(last) if last.0 == i && last.1 == j => {
                last.2 += re;
                last.3 += im;
            }
            _ => merged.push((i, j, re, im)),
        }
    }
    merged.retain(|&(_, _, re, im)| re != 0. || im != 0.);
    let mut col_ptrs = vec![0; ncols + 1];
    for &(_, j, ..) in &merged {
        col_ptrs[j + 1] += 1;
    }
    for j in 0..ncols {
        col_ptrs[j + 1] += col_ptrs[j];
    }
    let row_indices = merged.iter().map(|e| e.0).collect();
    let real = merged.iter().map(|e| e.2).collect();
    let imag = merged.iter().map(|e| e.3).collect();
    Ok((col_ptrs, row_indices, real, imag))
}

impl From<Sparse> for Value {
    fn from(v: Sparse) -> Self {
        Value::Sparse(v)
    }
}

// ---------------------------------------------------------------------------
// String arrays

/// A MATLAB `string` array, in column-major order
///
/// Unlike a char array, each element is a whole string, and may be `<missing>` (`None`).
///
/// ```
/// use matio_rs::pure::{MatFile, StringArray};
/// # let file = tempfile::NamedTempFile::new().unwrap();
/// MatFile::new()
///     .with("s", StringArray::scalar("hello"))?
///     .with("names", StringArray::row(["ada", "grace"]))?
///     .with("m", StringArray::new(vec![1, 2], vec![Some("x".into()), None])?)?
///     .save(&file)?;
/// let f = MatFile::load(&file)?;
/// let s: String = f.var("s")?;
/// let names: Vec<String> = f.var("names")?;
/// assert_eq!(f.get("m").unwrap().as_string().unwrap().strings(), [Some("x".into()), None]);
/// # assert_eq!((s.as_str(), names), ("hello", vec!["ada".to_string(), "grace".into()]));
/// # Ok::<(), matio_rs::pure::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct StringArray {
    pub(crate) dims: Vec<usize>,
    pub(crate) strings: Vec<Option<String>>,
}

impl StringArray {
    /// Creates a string array of dimensions `dims` from column-major elements
    pub fn new(dims: Vec<usize>, strings: Vec<Option<String>>) -> Result<Self> {
        check_dims(&dims, strings.len())?;
        Ok(Self { dims, strings })
    }
    /// A 1x1 string
    pub fn scalar(s: impl Into<String>) -> Self {
        Self {
            dims: vec![1, 1],
            strings: vec![Some(s.into())],
        }
    }
    /// A 1xN string array
    pub fn row<S: Into<String>>(strings: impl IntoIterator<Item = S>) -> Self {
        let strings: Vec<Option<String>> = strings.into_iter().map(|s| Some(s.into())).collect();
        Self {
            dims: vec![1, strings.len()],
            strings,
        }
    }
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    /// The elements, in column-major order; `None` is `<missing>`
    pub fn strings(&self) -> &[Option<String>] {
        &self.strings
    }
}

impl From<StringArray> for Value {
    fn from(s: StringArray) -> Self {
        Value::String(s)
    }
}

// ---------------------------------------------------------------------------
// Tables

/// A MATLAB table: named columns (variables) with the same number of rows
///
/// A column is any array whose first dimension is the number of rows: a numeric or
/// logical column vector or matrix, a cell column, a string column, a nested table...
///
/// ```
/// use matio_rs::pure::{MatFile, Numeric, StringArray, Table};
/// # let file = tempfile::NamedTempFile::new().unwrap();
/// let t = Table::new([
///     ("x", Numeric::new(vec![3, 1], vec![1f64, 2., 3.])?.into()),
///     ("name", StringArray::new(vec![3, 1], vec![Some("a".into()), Some("b".into()), None])?.into()),
/// ])?
/// .with_row_names(["r1", "r2", "r3"])?;
/// MatFile::new().with("t", t)?.save(&file)?;
///
/// let f = MatFile::load(&file)?;
/// let t = f.get("t").unwrap().as_table().unwrap();
/// assert_eq!((t.nrows(), t.names()), (3, &["x".to_string(), "name".into()][..]));
/// let x: Vec<f64> = t.column("x").unwrap().try_into()?;
/// # assert_eq!(x, [1., 2., 3.]);
/// # Ok::<(), matio_rs::pure::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// `[rows, columns]`
    pub(crate) dims: Vec<usize>,
    pub(crate) names: Vec<String>,
    pub(crate) columns: Vec<Value>,
    /// empty, or one name per row
    pub(crate) row_names: Vec<String>,
    /// MATLAB's table metadata (`Properties`) as read from a file, written back unchanged
    pub(crate) props: Option<Box<Value>>,
}

impl Table {
    /// Creates a table from `(name, column)` pairs
    ///
    /// The names must be unique and not empty, and the columns must have the same
    /// number of rows (their first dimension).
    pub fn new<N: Into<String>>(columns: impl IntoIterator<Item = (N, Value)>) -> Result<Self> {
        let (names, columns): (Vec<String>, Vec<Value>) =
            columns.into_iter().map(|(n, c)| (n.into(), c)).unzip();
        for (i, n) in names.iter().enumerate() {
            if n.is_empty() || names[..i].contains(n) {
                return Err(Error::InvalidName(format!("table variable {n:?}")));
            }
        }
        let nrows = columns.first().map_or(0, |c| c.dims()[0]);
        if let Some(c) = columns.iter().position(|c| c.dims()[0] != nrows) {
            return Err(Error::Shape(columns[c].dims().to_vec()));
        }
        Ok(Self {
            dims: vec![nrows, columns.len()],
            names,
            columns,
            row_names: Vec::new(),
            props: None,
        })
    }
    /// Sets the names of the rows, one per row
    pub fn with_row_names<S: Into<String>>(
        mut self,
        names: impl IntoIterator<Item = S>,
    ) -> Result<Self> {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        if !names.is_empty() && names.len() != self.nrows() {
            return Err(Error::Dims {
                dims: self.dims.clone(),
                len: names.len(),
            });
        }
        self.row_names = names;
        Ok(self)
    }
    /// `[rows, columns]`
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    pub fn nrows(&self) -> usize {
        self.dims[0]
    }
    /// The variable (column) names
    pub fn names(&self) -> &[String] {
        &self.names
    }
    pub fn columns(&self) -> &[Value] {
        &self.columns
    }
    /// The column named `name`
    pub fn column(&self, name: &str) -> Option<&Value> {
        self.names
            .iter()
            .position(|n| n == name)
            .map(|i| &self.columns[i])
    }
    /// The row names, empty if the rows are not named
    pub fn row_names(&self) -> &[String] {
        &self.row_names
    }
    /// A text field of the table metadata (`Description`, ...), if set
    fn text_property(&self, name: &str) -> Option<String> {
        let v = self.props.as_ref()?.field(name).ok()?;
        String::try_from(*v.first()?).ok().filter(|s| !s.is_empty())
    }
    /// A per-variable text field of the table metadata (`VariableUnits`, ...), if set
    fn column_property(&self, name: &str) -> Vec<String> {
        let Some(Ok(v)) = self.props.as_ref().map(|p| p.field(name)) else {
            return Vec::new();
        };
        v.first()
            .and_then(|v| Vec::<String>::try_from(*v).ok())
            .unwrap_or_default()
    }
    /// `Properties.Description`, if set
    pub fn description(&self) -> Option<String> {
        self.text_property("Description")
    }
    /// `Properties.VariableUnits`: one per column, or empty if not set
    pub fn units(&self) -> Vec<String> {
        self.column_property("VariableUnits")
    }
    /// `Properties.VariableDescriptions`: one per column, or empty if not set
    pub fn descriptions(&self) -> Vec<String> {
        self.column_property("VariableDescriptions")
    }
}

impl From<Table> for Value {
    fn from(t: Table) -> Self {
        Value::Table(t)
    }
}

// ---------------------------------------------------------------------------
// Datetimes

/// A MATLAB `datetime` array, in column-major order
///
/// Each element is a number of milliseconds since 1970-01-01 00:00:00, `NaN` for `NaT`.
/// With a time zone, that is UTC (a Unix time in milliseconds); without one (MATLAB's
/// default, "unzoned"), it is the wall-clock time read as if it were UTC.
///
/// MATLAB keeps sub-millisecond precision as a second, small part of each value:
/// [DateTime::fraction] (the time is `millis + fraction`).
///
/// ```
/// use matio_rs::pure::{DateTime, MatFile};
/// # let file = tempfile::NamedTempFile::new().unwrap();
/// // 2020-01-02 03:04:05.250 UTC
/// let t = DateTime::scalar(1_577_934_245_250.).with_time_zone("UTC");
/// MatFile::new().with("t", t)?.save(&file)?;
/// let t: DateTime = MatFile::load(&file)?.var("t")?;
/// assert_eq!((t.millis(), t.time_zone()), (&[1_577_934_245_250.][..], "UTC"));
/// # Ok::<(), matio_rs::pure::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DateTime {
    pub(crate) dims: Vec<usize>,
    pub(crate) millis: Vec<f64>,
    /// sub-millisecond corrections, when MATLAB stores them
    pub(crate) fraction: Option<Vec<f64>>,
    pub(crate) time_zone: String,
    pub(crate) format: String,
}

impl DateTime {
    /// A datetime array of dimensions `dims`, from column-major milliseconds since
    /// 1970-01-01 (`NaN` for `NaT`)
    pub fn new(dims: Vec<usize>, millis: Vec<f64>) -> Result<Self> {
        check_dims(&dims, millis.len())?;
        Ok(Self {
            dims,
            millis,
            fraction: None,
            time_zone: String::new(),
            format: String::new(),
        })
    }
    /// A 1x1 datetime
    pub fn scalar(millis: f64) -> Self {
        Self {
            dims: vec![1, 1],
            millis: vec![millis],
            fraction: None,
            time_zone: String::new(),
            format: String::new(),
        }
    }
    /// Sets the time zone (an IANA name such as `UTC` or `Europe/Paris`; empty: unzoned)
    pub fn with_time_zone(mut self, time_zone: impl Into<String>) -> Self {
        self.time_zone = time_zone.into();
        self
    }
    /// Sets the display format (MATLAB's `Format`, such as `yyyy-MM-dd HH:mm:ss`; empty:
    /// MATLAB's default)
    pub fn with_format(mut self, format: impl Into<String>) -> Self {
        self.format = format.into();
        self
    }
    pub fn dims(&self) -> &[usize] {
        &self.dims
    }
    /// Milliseconds since 1970-01-01, `NaN` for `NaT`
    pub fn millis(&self) -> &[f64] {
        &self.millis
    }
    /// The sub-millisecond part of each value, if MATLAB stored one
    pub fn fraction(&self) -> Option<&[f64]> {
        self.fraction.as_deref()
    }
    /// The time zone, empty if unzoned
    pub fn time_zone(&self) -> &str {
        &self.time_zone
    }
    /// The display format, empty for MATLAB's default
    pub fn format(&self) -> &str {
        &self.format
    }
}

impl From<DateTime> for Value {
    fn from(t: DateTime) -> Self {
        Value::DateTime(t)
    }
}
