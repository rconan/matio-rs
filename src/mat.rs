use crate::{
    MatArray, MatFile, MatFileRead, MatFileWrite, MatioError, MayBeFrom, MayBeInto, Result,
    pure::{self, Struct, Value},
};
use std::marker::PhantomData;

/// Matlab variable
///
/// A named [Value]. The fields of a structure are held as [Mat]s, so they can be
/// borrowed with [Mat::field].
pub struct Mat<'a> {
    pub(crate) name: String,
    pub(crate) inner: Inner<'a>,
    pub(crate) marker: PhantomData<&'a ()>,
}

pub(crate) enum Inner<'a> {
    Value(Value),
    /// a structure array: `fields[i * names.len() + f]` is field `f` of element `i`
    Struct {
        dims: Vec<usize>,
        names: Vec<String>,
        fields: Vec<Mat<'a>>,
    },
}

impl<'a> Mat<'a> {
    /// Creates the Matlab variable `name` from anything that converts into a [Value]
    ///
    /// ```
    /// use matio_rs::{Mat, MatFile, pure::Sparse};
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// let sp = Sparse::new(3, 3, [(0, 0, 1.), (2, 1, 2.)])?;
    /// MatFile::save(&file)?.write(Mat::new("sp", sp));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new<S: Into<String>, V: Into<Value>>(name: S, value: V) -> Self {
        Self::from_value(name.into(), value.into())
    }
    pub(crate) fn from_value(name: String, value: Value) -> Self {
        let inner = match value {
            Value::Struct(Struct {
                dims,
                fields: names,
                values,
            }) => {
                let fields = values
                    .into_iter()
                    .zip(names.iter().cycle())
                    .map(|(v, n)| Mat::from_value(n.clone(), v))
                    .collect();
                Inner::Struct {
                    dims,
                    names,
                    fields,
                }
            }
            value => Inner::Value(value),
        };
        Mat {
            name,
            inner,
            marker: PhantomData,
        }
    }
    /// Returns the name of the Matlab variable
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Returns the Matlab variable as a [Value]
    pub fn into_value(self) -> Value {
        match self.inner {
            Inner::Value(v) => v,
            Inner::Struct {
                dims,
                names,
                fields,
            } => Value::Struct(Struct {
                dims,
                fields: names,
                values: fields.into_iter().map(Mat::into_value).collect(),
            }),
        }
    }
    /// The [Value] of a variable that isn't a structure
    pub(crate) fn value(&self) -> Result<&Value> {
        match &self.inner {
            Inner::Value(v) => Ok(v),
            Inner::Struct { .. } => Err(MatioError::TypeMismatch(
                self.name.clone(),
                "an array".into(),
                pure::Class::Struct.to_string(),
            )),
        }
    }
    /// Returns the rank (# of dimensions) of the Matlab variable
    pub fn rank(&self) -> usize {
        self.dims().len()
    }
    /// Returns the dimensions of the Matlab variable
    pub fn dims(&self) -> Vec<usize> {
        match &self.inner {
            Inner::Value(v) => v.dims().to_vec(),
            Inner::Struct { dims, .. } => dims.clone(),
        }
    }
    /// Returns the number of elements of the Matlab variable
    pub fn len(&self) -> usize {
        self.dims().into_iter().product()
    }
    /// Returns `true` if the Matlab variable has no elements
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Returns the field `name` from a Matlab structure, one [Mat] per structure element
    pub fn field<S: Into<String>>(&self, name: S) -> Result<Vec<&Mat<'_>>> {
        let Inner::Struct { fields, .. } = &self.inner else {
            let found = self.value()?.class().to_string();
            return Err(MatioError::TypeMismatch(
                self.name.clone(),
                pure::Class::Struct.to_string(),
                found,
            ));
        };
        let field_name: String = name.into();
        let field_value: Vec<&Mat> = fields.iter().filter(|f| f.name == field_name).collect();
        if field_value.is_empty() {
            Err(MatioError::FieldNotFound(field_name))
        } else {
            Ok(field_value)
        }
    }
}

impl<'a> MatFile<'a> {
    /// Read from a [MatFile] the Matlab [Mat] variable `name`
    pub fn read<S: Into<String>>(&self, name: S) -> Result<Mat<'a>> {
        let name = name.into();
        let value = self.get(&name)?.clone();
        Ok(Mat::from_value(name, value))
    }
    /// Write to a [MatFile] the Matlab [Mat] variable `name`
    ///
    /// Errors are ignored: use [MatFileWrite::var] to get them.
    pub fn write(&self, var: Mat<'a>) -> &Self {
        let _ = self.try_write(var);
        self
    }
}
impl<'a> MatFileRead<'a> {
    /// Read from a [MatFileRead]er the Matlab [Mat] variable `name`
    ///
    /// Reading a scalar Matlab variable: a = π
    /// ```
    /// use matio_rs::MatFile;
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// # let data_path = file.path();
    /// # let mat_file = MatFile::save(&data_path)?.var("a", std::f64::consts::PI)?;
    /// let a: f64 = MatFile::load(data_path)?.var("a")?;
    /// println!("{a:?}");
    /// # Ok::<(), matio_rs::MatioError>(())
    /// ```
    ///
    /// Reading a Matlab vector: b = [3.0, 1.0, 4.0, 1.0, 6.0]
    /// ```
    /// use matio_rs::MatFile;
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// # let data_path = file.path();
    /// # let mat_file = MatFile::save(&data_path)?.var("b", vec![3.0, 1.0, 4.0, 1.0, 6.0])?;
    /// let b: Vec<f64> = MatFile::load(data_path)?.var("b")?;
    /// println!("{b:?}");
    /// # Ok::<(), matio_rs::MatioError>(())
    /// ```
    pub fn var<S: Into<String>, T>(&self, name: S) -> Result<T>
    where
        Mat<'a>: MayBeInto<T>,
    {
        self.read(name).and_then(|mat| mat.maybe_into())
    }
}

impl<'a> MatFileWrite<'a> {
    /// Write to a [MatFileWrite]r the Matlab [Mat] variable `name`
    ///
    /// Saving to a mat file
    /// ```
    /// use matio_rs::MatFile;
    /// # let file = tempfile::NamedTempFile::new().unwrap();
    /// # let data_path = file.path();
    /// let mut b = (0..5).map(|x| (x as f64).cosh()).collect::<Vec<f64>>();
    /// MatFile::save(data_path)?
    /// .var("a", 2f64.sqrt())?
    /// .var("b", &b)?;
    /// # Ok::<(), matio_rs::MatioError>(())
    /// ```
    pub fn var<S: Into<String>, T>(&self, name: S, data: T) -> Result<&Self>
    where
        Mat<'a>: MayBeFrom<T>,
    {
        let mat: Mat<'a> = MayBeFrom::<T>::maybe_from(name, data)?;
        self.try_write(mat)?;
        Ok(self)
    }
    /// Write to a [MatFileWrite]r the Matlab [Mat] variable `name` as a N-dimensition array [MatArray]
    ///
    /// The data is aligned according to and in the order of the dimension vector dims
    pub fn array<S: Into<String>, T>(&self, name: S, data: &'a [T], dims: Vec<u64>) -> Result<&Self>
    where
        Mat<'a>: MayBeFrom<MatArray<'a, T>>,
    {
        let mat_array = MatArray::new(data, dims);
        self.var(name, mat_array)?;
        Ok(self)
    }
}
