/*!
Pure-Rust MAT-file reader and writer

Reads and writes Level-5 MAT-files (MATLAB `-v6` and `-v7`) and, with the default `v73`
feature, HDF5-based v7.3 files (see [Version]). This is the backend of [crate::MatFile],
and a lower-level API of its own built around [Value].

Reading accepts compressed or uncompressed files of either byte order. Writing produces
little-endian files, zlib-compressed by default like MATLAB's `-v7`, with text stored as
UTF-16 like MATLAB does.

Sparse arrays are read and written as [Sparse], MATLAB `string` arrays as [StringArray],
tables as [Table] and `datetime` arrays as [DateTime]. Not supported: Level-4 files, and
the other objects (`duration`, timetables, classes, ...), function handles and Java
objects, which are read as [Value::Unsupported] and can't be written.

Writing and reading back
```
use matio_rs::pure::{MatFile, Struct};
# let file = tempfile::NamedTempFile::new().unwrap();

MatFile::new()
    .with("a", 1f64)?
    .with("b", vec![1u16, 2, 3])?
    .with("c", "qwerty")?
    .with("d", vec!["cogito", "ergo sum"])?
    .with("s", Struct::from_fields([("x", 1.5f64), ("y", 2.5)])?)?
    .save(&file)?;

let mat_file = MatFile::load(&file)?;
let a: f64 = mat_file.var("a")?;
let b: Vec<u16> = mat_file.var("b")?;
let c: String = mat_file.var("c")?;
let d: Vec<String> = mat_file.var("d")?;
let x: f64 = mat_file.get("s").unwrap().field("x")?[0].try_into()?;
# assert_eq!((a, b, c.as_str(), x), (1., vec![1, 2, 3], "qwerty", 1.5));
# assert_eq!(d, ["cogito", "ergo sum"]);
# Ok::<(), Box<dyn std::error::Error>>(())
```

N-dimensional arrays are built from column-major data
```
use matio_rs::pure::{MatFile, Numeric};
# let file = tempfile::NamedTempFile::new().unwrap();
let data: Vec<i32> = (0..24).collect();
MatFile::new()
    .with("array", Numeric::new(vec![3, 4, 2], data)?)?
    .save(&file)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```
*/

mod convert;
mod mcos;
mod parse;
#[cfg(feature = "serde")]
mod serde_value;
#[cfg(feature = "v73")]
mod v73;
mod value;
pub(crate) mod write;

#[cfg(feature = "serde")]
pub use serde_value::{from_value, to_value};
pub use value::{
    Cell, Char, Class, Data, DateTime, Numeric, Sparse, StringArray, Struct, Table, Value,
};

use std::{
    io::{BufWriter, Read, Write},
    path::Path,
};
use thiserror::Error;

/// Errors of the pure-Rust reader and writer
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
    #[error("dimensions {dims:?} do not fit {len} elements (at least 2 dimensions are required)")]
    Dims { dims: Vec<usize>, len: usize },
    #[error("invalid MATLAB name: {0}")]
    InvalidName(String),
    #[error("{0} is too large for a Level-5 MAT-file")]
    TooLarge(usize),
    #[error("{0}")]
    Serde(String),
    #[error("invalid sparse array: {0}")]
    Sparse(String),
    #[error("HDF5: {0}")]
    Hdf5(String),
}
pub type Result<T> = std::result::Result<T, Error>;

/// Checks a MATLAB variable or field name: a letter, then up to 62 letters, digits or `_`
pub(crate) fn check_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= 63;
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidName(format!("{name:?}")))
    }
}

/// Compression of the variables of a written MAT-file
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    /// Uncompressed, like MATLAB `-v6`
    None,
    /// zlib-compressed, like MATLAB `-v7`
    #[default]
    Zlib,
}

/// The format of MAT-file bytes, from the version in their header
fn version(bytes: &[u8]) -> Version {
    match bytes.get(124..126) {
        Some([0x00, 0x02]) | Some([0x02, 0x00]) => Version::V73,
        _ => Version::V7,
    }
}

/// Format of a written MAT-file
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Version {
    /// Level 5, like MATLAB `-v7` (or `-v6` with [Compression::None])
    #[default]
    V7,
    /// HDF5-based, like MATLAB `-v7.3` (`v73` feature): no 2 GB limit on variables
    ///
    /// Written uncompressed, whatever the [Compression]: MATLAB only loads v7.3 files in
    /// the HDF5 1.8 format, which can't hold the compressed datasets this crate writes.
    /// Compressed v7.3 files written by MATLAB are read.
    V73,
}

/// A MAT-file in memory
#[derive(Debug, Clone, Default)]
pub struct MatFile {
    header: String,
    vars: Vec<(String, Value)>,
    compression: Compression,
    version: Version,
}

impl MatFile {
    /// Creates an empty MAT-file
    pub fn new() -> Self {
        Self::default()
    }
    /// Loads a MAT-file from disk
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::from_vec(std::fs::read(path)?)
    }
    /// Loads a MAT-file from a reader
    pub fn from_reader<R: Read>(mut reader: R) -> Result<Self> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::from_vec(bytes)
    }
    /// Loads a MAT-file from its bytes
    ///
    /// The bytes of a v7.3 file are copied for the HDF5 reader: [MatFile::load] and
    /// [MatFile::from_reader] avoid that copy.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(Self::parsed(parse::parse_file(bytes)?, version(bytes)))
    }
    /// Loads a MAT-file from bytes it takes ownership of
    fn from_vec(bytes: Vec<u8>) -> Result<Self> {
        match version(&bytes) {
            #[cfg(feature = "v73")]
            Version::V73 => Ok(Self::parsed(v73::parse_file(bytes)?, Version::V73)),
            _ => Self::from_bytes(&bytes),
        }
    }
    fn parsed((header, vars): (String, Vec<(String, Value)>), version: Version) -> Self {
        Self {
            header,
            vars,
            compression: Compression::default(),
            // the version a loaded file is saved back with
            version,
        }
    }
    /// Descriptive text of the header of a loaded MAT-file (empty for a new one)
    pub fn header(&self) -> &str {
        &self.header
    }
    /// Format of the file: of the loaded file, or the one it is written with
    pub fn file_version(&self) -> Version {
        self.version
    }
    /// Variable names, in file order (name order for v7.3 files)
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
        let value = self.get(name).ok_or_else(|| Error::NotFound(name.into()))?;
        T::try_from(value).map_err(|e| Error::Variable {
            name: name.into(),
            source: Box::new(e),
        })
    }
    /// Sets the variable `name`, replacing any variable of the same name
    pub fn insert<N: Into<String>, V: Into<Value>>(
        &mut self,
        name: N,
        value: V,
    ) -> Result<&mut Self> {
        let name = name.into();
        check_name(&name)?;
        let value = value.into();
        match self.vars.iter_mut().find(|(n, _)| *n == name) {
            Some((_, v)) => *v = value,
            None => self.vars.push((name, value)),
        }
        Ok(self)
    }
    /// Sets the variable `name` and returns the MAT-file, for chaining
    pub fn with<N: Into<String>, V: Into<Value>>(mut self, name: N, value: V) -> Result<Self> {
        self.insert(name, value)?;
        Ok(self)
    }
    /// Removes and returns the variable `name`
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        let i = self.vars.iter().position(|(n, _)| n == name)?;
        Some(self.vars.remove(i).1)
    }
    /// Sets the compression used when writing (zlib by default; v7 files only)
    pub fn compression(mut self, compression: Compression) -> Self {
        self.compression = compression;
        self
    }
    /// Sets the format used when writing (v7 by default, or the format of a loaded file)
    ///
    /// ```
    /// # #[cfg(feature = "v73")] {
    /// use matio_rs::pure::{MatFile, Version};
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// MatFile::new()
    ///     .with("a", vec![1f64, 2., 3.])?
    ///     .version(Version::V73)
    ///     .save(&file)?;
    /// assert_eq!(MatFile::load(&file)?.file_version(), Version::V73);
    /// # }
    /// # Ok::<(), matio_rs::pure::Error>(())
    /// ```
    pub fn version(mut self, version: Version) -> Self {
        self.version = version;
        self
    }
    /// Writes the MAT-file to disk
    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        let mut w = BufWriter::new(std::fs::File::create(path)?);
        self.write_to(&mut w)?;
        w.flush()?;
        Ok(())
    }
    /// Writes the MAT-file to a writer
    pub fn write_to<W: Write>(&self, mut writer: W) -> Result<()> {
        match self.version {
            Version::V7 => write::write_file(&mut writer, &self.vars, self.compression),
            #[cfg(feature = "v73")]
            Version::V73 => v73::write_file(&mut writer, &self.vars),
            #[cfg(not(feature = "v73"))]
            Version::V73 => Err(Error::Unsupported(
                "writing v7.3 MAT-files needs the `v73` feature".into(),
            )),
        }
    }
    /// Returns the bytes of the MAT-file
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write_to(&mut bytes)?;
        Ok(bytes)
    }
}

/// serde support (`serde` feature): see [to_value] for the Rust ↔ MATLAB mapping
#[cfg(feature = "serde")]
impl MatFile {
    /// Sets the variable `name` to a serializable Rust value
    pub fn serialize<N, T>(&mut self, name: N, value: &T) -> Result<&mut Self>
    where
        N: Into<String>,
        T: serde::Serialize + ?Sized,
    {
        self.insert(name, to_value(value)?)
    }
    /// Deserializes the variable `name` into a Rust value
    pub fn deserialize<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T> {
        let value = self.get(name).ok_or_else(|| Error::NotFound(name.into()))?;
        from_value(value.clone()).map_err(|e| Error::Variable {
            name: name.into(),
            source: Box::new(e),
        })
    }
    /// Creates a MAT-file with one variable per field of a serializable struct (or map)
    ///
    /// ```
    /// use matio_rs::pure::MatFile;
    /// use serde::{Deserialize, Serialize};
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    ///
    /// #[derive(Debug, PartialEq, Serialize, Deserialize)]
    /// struct Point {
    ///     x: f64,
    ///     y: f64,
    /// }
    /// #[derive(Debug, PartialEq, Serialize, Deserialize)]
    /// struct Run {
    ///     time: Vec<f64>,   // 1x3 double
    ///     label: String,    // char
    ///     path: Vec<Point>, // 1x2 struct array with fields x and y
    /// }
    ///
    /// let run = Run {
    ///     time: vec![0., 0.1, 0.2],
    ///     label: "first".into(),
    ///     path: vec![Point { x: 0., y: 0. }, Point { x: 1., y: 2. }],
    /// };
    /// MatFile::from_serde(&run)?.save(&file)?;
    ///
    /// let back: Run = MatFile::load(&file)?.to_serde()?;
    /// assert_eq!(back, run);
    /// # Ok::<(), matio_rs::pure::Error>(())
    /// ```
    pub fn from_serde<T: serde::Serialize + ?Sized>(value: &T) -> Result<Self> {
        match to_value(value)? {
            Value::Struct(s) if s.dims() == [1, 1] => {
                let mut file = Self::new();
                for (name, value) in s.fields.into_iter().zip(s.values) {
                    file.insert(name, value)?;
                }
                Ok(file)
            }
            v => Err(Error::TypeMismatch {
                expected: "a struct or a map".into(),
                found: v.class().to_string(),
            }),
        }
    }
    /// Deserializes the variables of the MAT-file into the fields of a Rust struct (or map)
    ///
    /// Variables without a matching field are ignored, unless the struct is marked
    /// `#[serde(deny_unknown_fields)]`.
    pub fn to_serde<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        let (fields, values) = self.vars.iter().cloned().unzip();
        from_value(Value::Struct(Struct {
            dims: vec![1, 1],
            fields,
            values,
        }))
    }
}
