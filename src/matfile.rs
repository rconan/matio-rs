use crate::{
    Mat, MatioError, Result,
    pure::{self, Compression, Value},
};
use std::{cell::RefCell, fs::File, io::Write, marker::PhantomData, ops::Deref, path::Path};

/// Mat file
pub struct MatFile<'a> {
    inner: Inner,
    marker: PhantomData<&'a ()>,
}
enum Inner {
    Read(pure::MatFile),
    /// variables are appended to the file as they are written
    Write(RefCell<File>),
}
/// [Mat file](crate::MatFile) reader
pub struct MatFileRead<'a>(MatFile<'a>);
impl<'a> Deref for MatFileRead<'a> {
    type Target = MatFile<'a>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<'a> MatFileRead<'a> {
    /// Prints the name and dimensions of the variables within a [MatFile]
    pub fn info(&self) {
        for (name, value) in self.pure().iter() {
            println!("Matlab var.: {name:?} with dims: {:?}", value.dims());
        }
    }
    /// Returns the names of the variables, in file order
    pub fn names(&self) -> Vec<String> {
        self.pure().names().map(String::from).collect()
    }
    /// Returns the content of the MAT-file as a [pure::MatFile]
    pub fn pure(&self) -> &pure::MatFile {
        match &self.0.inner {
            Inner::Read(f) => f,
            Inner::Write(_) => unreachable!("a reader is created from a loaded file"),
        }
    }
}
/// [Mat file](crate::MatFile) writer
pub struct MatFileWrite<'a>(MatFile<'a>);
impl<'a> Deref for MatFileWrite<'a> {
    type Target = MatFile<'a>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<'a> MatFile<'a> {
    /// Loads [Mat](crate::Mat) variables from a mat file
    ///
    /// ```
    /// use matio_rs::MatFile;
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// # let data_path = file.path();
    /// # MatFile::save(data_path)?;
    /// let mat_file = MatFile::load(data_path)?;
    /// # Ok::<(), matio_rs::MatioError>(())
    /// ```
    pub fn load<P: AsRef<Path>>(path: P) -> Result<MatFileRead<'a>> {
        let file = pure::MatFile::load(path)?;
        Ok(MatFileRead(MatFile {
            inner: Inner::Read(file),
            marker: PhantomData,
        }))
    }
    /// Saves [Mat](crate::Mat) variables to a mat file
    ///
    /// The file is created right away, and each variable is appended to it uncompressed
    /// as soon as it is written.
    ///
    /// ```
    /// use matio_rs::MatFile;
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// # let data_path = file.path();
    /// let mat_file = MatFile::save(data_path)?;
    /// # Ok::<(), matio_rs::MatioError>(())
    /// ```
    pub fn save<P: AsRef<Path>>(path: P) -> Result<MatFileWrite<'a>> {
        let mut file = File::create(path)?;
        file.write_all(&pure::write::header())?;
        Ok(MatFileWrite(MatFile {
            inner: Inner::Write(RefCell::new(file)),
            marker: PhantomData,
        }))
    }
    /// The variable `name` of a loaded file
    pub(crate) fn get(&self, name: &str) -> Result<&Value> {
        match &self.inner {
            Inner::Read(f) => f
                .get(name)
                .ok_or_else(|| MatioError::MatVarRead(name.into())),
            Inner::Write(_) => Err(MatioError::WriteOnly),
        }
    }
    /// Appends a variable to a file being saved
    pub(crate) fn try_write(&self, var: Mat<'a>) -> Result<()> {
        let Inner::Write(file) = &self.inner else {
            return Err(MatioError::ReadOnly);
        };
        let name = var.name.clone();
        let bytes = pure::write::variable(&name, &var.into_value(), Compression::None)
            .map_err(|e| MatioError::from_pure(&name, e))?;
        file.borrow_mut().write_all(&bytes)?;
        Ok(())
    }
}
