/*!
Pure-Rust MAT-file reader (experimental)

Reads Level-5 MAT-files (MATLAB `-v6` and `-v7`, compressed or not, either byte order)
without the matio C library. Enabled with the `pure` feature.

Not supported yet: writing, v7.3 (HDF5) and Level-4 files, and the sparse, object,
function-handle and opaque classes (these are returned as [Value::Unsupported]).

```
# use tempfile::NamedTempFile;
# let file = NamedTempFile::new().unwrap();
# matio_rs::MatFile::save(&file)?
#     .var("a", 1f64)?
#     .var("b", vec![1u16, 2, 3])?
#     .var("c", "qwerty")?;
use matio_rs::pure::MatFile;

let mat_file = MatFile::load(&file)?;
let a: f64 = mat_file.var("a")?;
let b: Vec<u16> = mat_file.var("b")?;
let c: String = mat_file.var("c")?;
# assert_eq!((a, b, c.as_str()), (1., vec![1, 2, 3], "qwerty"));
# Ok::<(), Box<dyn std::error::Error>>(())
```
*/

mod convert;
mod parse;
mod value;

pub use value::{Cell, Char, Class, Data, Numeric, Struct, Value};

use std::{io::Read, path::Path};
use thiserror::Error;

/// Errors of the pure-Rust reader
#[derive(Error, Debug)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("not a Level-5 MAT-file: {0}")]
    NotMat(String),
    #[error("unsupported MAT-file: {0}")]
    Unsupported(String),
    #[error("malformed MAT-file: {0}")]
    Malformed(String),
    #[error("variable {0} not found")]
    NotFound(String),
    #[error("variable {name}: {source}")]
    Variable {
        name: String,
        #[source]
        source: Box<Error>,
    },
    #[error("expected {expected}, found {found}")]
    TypeMismatch { expected: String, found: String },
    #[error("cannot convert an array of {0} elements into a scalar")]
    Scalar(usize),
    #[error("expected rank 2, found {0}")]
    Rank(usize),
    #[error("expected a row vector, found dimensions {0:?}")]
    Shape(Vec<usize>),
    #[error("field {0} not found")]
    FieldNotFound(String),
    #[error("invalid character data")]
    Char,
}
pub type Result<T> = std::result::Result<T, Error>;

/// A MAT-file loaded in memory
#[derive(Debug, Clone)]
pub struct MatFile {
    header: String,
    vars: Vec<(String, Value)>,
}

impl MatFile {
    /// Loads a MAT-file from disk
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::from_bytes(&std::fs::read(path)?)
    }
    /// Loads a MAT-file from a reader
    pub fn from_reader<R: Read>(mut reader: R) -> Result<Self> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }
    /// Loads a MAT-file from its bytes
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let (header, vars) = parse::parse_file(bytes)?;
        Ok(Self { header, vars })
    }
    /// Descriptive text of the MAT-file header
    pub fn header(&self) -> &str {
        &self.header
    }
    /// Variable names, in file order
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.vars.iter().map(|(n, _)| n.as_str())
    }
    /// Variables, in file order
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.vars.iter().map(|(n, v)| (n.as_str(), v))
    }
    /// Returns the variable `name`
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.vars.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
    /// Returns the variable `name` converted into `T`
    pub fn var<T>(&self, name: &str) -> Result<T>
    where
        T: for<'v> TryFrom<&'v Value, Error = Error>,
    {
        let value = self
            .get(name)
            .ok_or_else(|| Error::NotFound(name.into()))?;
        T::try_from(value).map_err(|e| Error::Variable {
            name: name.into(),
            source: Box::new(e),
        })
    }
}
