/*!
# MATLAB MAT-file I/O in pure Rust

Reads and writes MAT-files without any C dependency: Level 5 (MATLAB `-v6` and `-v7`), and
HDF5-based v7.3 with the default `v73` feature. [MatFile] reads every format and writes
Level 5; v7.3 files are written with [pure::MatFile::version].

Up to version 1.x, this crate wrapped the [MATIO](https://github.com/tbeu/matio) C library.
The same [MatFile] API is now implemented on top of the [pure] module, which also offers a
lower-level API built around [pure::Value] (with serde support under the `serde` feature).

## Examples

Saving to a Mat file
```
use matio_rs::MatFile;
# let file = tempfile::NamedTempFile::new().unwrap();
# let data_path = file.path();
MatFile::save(data_path)?
    .var("a", 1i8)?
    .var("b", 2f32)?
    .var("c", &vec![3u16; 3])?
    .var("d", "qwerty")?
    .var("e", (1.2f64, 3.45f64, 6.789f64))?
    .var("f", vec!["cogito", "ergo sum"])?;
# Ok::<(), matio_rs::MatioError>(())
```
and then loading the data back into Rust
```
# use matio_rs::MatFile;
# let file = tempfile::NamedTempFile::new().unwrap();
# let data_path = file.path();
# MatFile::save(data_path)?
#   .var("a", 1i8)?
#    .var("b", 2f32)?
#    .var("c", &vec![3u16; 3])?
#    .var("d", "qwerty")?
#    .var("e",(1.2f64,3.45f64,6.789f64))?
#    .var("f", vec!["cogito", "ergo sum"])?;
let mat_file = MatFile::load(data_path)?;
let a: i8 = mat_file.var("a")?;
let b: f32 = mat_file.var("b")?;
let c: Vec<u16> = mat_file.var("c")?;
let d: String = mat_file.var("d")?;
let e: Vec<f64> = mat_file.var("e")?;
let f: Vec<String> = mat_file.var("f")?;
# Ok::<(), matio_rs::MatioError>(())
```

Saving data to a Matlab structure
```
use matio_rs::{MatFile, Mat, MayBeFrom};
# let file = tempfile::NamedTempFile::new()?;
# let data_path = file.path();
let mat_a = Mat::maybe_from("fa", 123f64)?;
let b = vec![0i32, 1, 2, 3, 4];
let mat_v = Mat::maybe_from("fb", &b)?;
let data = vec![mat_a, mat_v];
let mat_struct = Mat::maybe_from("s", data)?;
let mat_file = MatFile::save(data_path)?;
mat_file.write(mat_struct);
# Ok::<(), matio_rs::MatioError>(())
```
and then loading the structure fields back into Rust variables
```
use matio_rs::{MatFile, Mat, MayBeInto};
# use matio_rs::{MayBeFrom};
# let file = tempfile::NamedTempFile::new()?;
# let data_path = file.path();
# let mat_a = Mat::maybe_from("fa", 123f64)?;
# let b = vec![0i32, 1, 2, 3, 4];
# let mat_v = Mat::maybe_from("fb", &b)?;
# let data = vec![mat_a, mat_v];
# let mat_struct = Mat::maybe_from("s", data)?;
# let mat_file = MatFile::save(data_path)?;
# mat_file.write(mat_struct);
let mat_file = MatFile::load(&data_path)?;
let mat: Mat = mat_file.var("s")?;
let a: f64 = mat
    .field("fa")?
    .get(0).unwrap()
    .maybe_into()?;
let b: Vec<i32> = mat
    .field("fb")?
    .get(0).unwrap()
    .maybe_into()?;
# Ok::<(), matio_rs::MatioError>(())
```

Rust structure with the [MatIO] derive attribute can be dispatched like any other variables:
```
use matio_rs::{MatFile, MatIO};
# use tempfile::NamedTempFile;

#[derive(Debug, Default, MatIO)]
struct SMat {
    a: f64,
    b: Vec<u32>,
    s: Nested,
}
#[derive(Debug, Default, MatIO)]
struct Nested {
    a: f64,
    b: Vec<u32>,
}
let n = Nested {
    a: 1f64,
    b: vec![2, 3, 4, 5],
};
let a = SMat {
    a: 1f64,
    b: vec![2, 3, 4, 5],
    s: n,
};
# let file = NamedTempFile::new().unwrap();
MatFile::save(&file)?.var("a", &a)?;
let aa: SMat = MatFile::load(file)?.var("a")?;
# Ok::<(), matio_rs::MatioError>(())
```

Saving a Rust vector into a 3D Matlab array
```
use matio_rs::{MatFile, MatArray};
# use tempfile::NamedTempFile;
# let file = NamedTempFile::new().unwrap();
let data: Vec<_> = (0..24).collect();
MatFile::save(&file)?
        .array("array", &data, vec![3, 4, 2])?;
# Ok::<(), matio_rs::MatioError>(())
```

[nalgebra](https://docs.rs/nalgebra/latest/nalgebra/) vectors and matrices can be read from and
 written to Mat files providing the `nalgebra` feature
```
use matio_rs::MatFile;
# use tempfile::NamedTempFile;
# let file = NamedTempFile::new().unwrap();
# #[cfg(feature = "nalgebra")] {
let na_v = nalgebra::DVector::from_iterator(5, 0..5);
MatFile::save(&file).unwrap().var("na_v", &na_v).unwrap();
let v: nalgebra::DMatrix<i32> = MatFile::load(file).unwrap().var("na_v").unwrap();
# }
```
```
use matio_rs::MatFile;
# use tempfile::NamedTempFile;
# let file = NamedTempFile::new().unwrap();
# #[cfg(feature = "nalgebra")] {
let na_m = nalgebra::DMatrix::from_iterator(3, 2, 0..6);
MatFile::save(&file).unwrap().var("na_m", &na_m).unwrap();
let m: nalgebra::DMatrix<i32> = MatFile::load(file).unwrap().var("na_m").unwrap();
# }
```
*/

use std::io;
use thiserror::Error;

mod matfile;
pub use matfile::{MatFile, MatFileRead, MatFileWrite};
mod mat;
pub use mat::Mat;
mod convert;
pub use convert::{MayBeFrom, MayBeInto};
pub use derive::MatIO;
mod mat_array;
pub use mat_array::MatArray;
pub mod pure;

#[derive(Error, Debug)]
pub enum MatioError {
    #[error("mat file I/O failed")]
    NoFile(#[from] io::Error),
    #[error("reading mat var {0} failed")]
    MatVarRead(String),
    #[error("structure fields missing")]
    NoFields,
    #[error("structure fields have different sizes {0:?}")]
    FieldSize(Vec<usize>),
    #[error("Matlab var. {0}: expected Matlab type {1} found {2}")]
    TypeMismatch(String, String, String),
    #[error("Matlab var. {0}: cannot convert a Matlab array of length {1} into a Rust scalar")]
    Scalar(String, usize),
    #[error("Field {0} not found")]
    FieldNotFound(String),
    #[error("expected rank 2, found {0}")]
    Rank(usize),
    #[error("variables can't be read from a mat file opened for writing")]
    WriteOnly,
    #[error("variables can't be written to a mat file opened for reading")]
    ReadOnly,
    #[error("Matlab var. {0}")]
    Var(String, #[source] pure::Error),
    #[error(transparent)]
    Pure(pure::Error),
}
pub type Result<T> = std::result::Result<T, MatioError>;

impl From<pure::Error> for MatioError {
    fn from(e: pure::Error) -> Self {
        match e {
            pure::Error::Io(e) => Self::NoFile(e),
            pure::Error::NotFound(name) => Self::MatVarRead(name),
            pure::Error::Variable { name, source } => Self::from_pure(&name, *source),
            e => Self::Pure(e),
        }
    }
}
impl MatioError {
    /// Maps an error of the pure-Rust API about the variable `name`
    pub(crate) fn from_pure(name: &str, e: pure::Error) -> Self {
        use pure::Error as E;
        match e {
            E::TypeMismatch { expected, found } => Self::TypeMismatch(name.into(), expected, found),
            E::Scalar(n) => Self::Scalar(name.into(), n),
            E::Rank(r) => Self::Rank(r),
            E::FieldNotFound(f) => Self::FieldNotFound(f),
            E::Io(e) => Self::NoFile(e),
            e => Self::Var(name.into(), e),
        }
    }
}
