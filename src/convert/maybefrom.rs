use crate::{
    Mat, MatArray, MatioError, Result,
    pure::{Numeric, Struct, Value},
};

/// Convert a Rust data type into a [Mat] variable
pub trait MayBeFrom<T> {
    fn maybe_from<S: Into<String>>(name: S, data: T) -> Result<Self>
    where
        Self: Sized;
}

/// Rust types with a [Value] conversion
macro_rules! from_value {
    ( $( $(#[$attr:meta])* $t:ty ),+ $(,)? ) => {
        $(
        $(#[$attr])*
        impl<'a> MayBeFrom<$t> for Mat<'a> {
            fn maybe_from<S: Into<String>>(name: S, data: $t) -> Result<Self> {
                Ok(Mat::new(name, data))
            }
        }
        )+
    };
}

/// Builds a numeric array
fn numeric<'a, T>(name: String, dims: Vec<usize>, data: Vec<T>) -> Result<Mat<'a>>
where
    T: Copy,
    crate::pure::Data: From<Vec<T>>,
{
    let value = Numeric::new(dims, data).map_err(|e| MatioError::from_pure(&name, e))?;
    Ok(Mat::new(name, value))
}

macro_rules! maybe_from {
    ( $( $rs:ty ),+ ) => {
	    $(
            from_value!($rs, &[$rs], Vec<$rs>, &Vec<$rs>);

            impl<'a> MayBeFrom<($rs,)> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, data: ($rs,)) -> Result<Self> {
                    MayBeFrom::<Vec<$rs>>::maybe_from(name, vec![data.0])
                }
            }
            impl<'a> MayBeFrom<($rs,$rs)> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, data: ($rs,$rs)) -> Result<Self> {
                    MayBeFrom::<Vec<$rs>>::maybe_from(name, vec![data.0,data.1])
                }
            }
            impl<'a> MayBeFrom<($rs,$rs,$rs)> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, data: ($rs,$rs,$rs)) -> Result<Self> {
                    MayBeFrom::<Vec<$rs>>::maybe_from(name, vec![data.0,data.1,data.2])
                }
            }
            impl<'a> MayBeFrom<($rs,$rs,$rs,$rs)> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, data: ($rs,$rs,$rs,$rs)) -> Result<Self> {
                    MayBeFrom::<Vec<$rs>>::maybe_from(name, vec![data.0,data.1,data.2,data.3])
                }
            }
            impl<'a> MayBeFrom<($rs,$rs,$rs,$rs,$rs)> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, data: ($rs,$rs,$rs,$rs,$rs)) -> Result<Self> {
                    MayBeFrom::<Vec<$rs>>::maybe_from(name, vec![data.0,data.1,data.2,data.3,data.4])
                }
            }

            impl<'a> MayBeFrom<MatArray<'a, $rs>> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, mat_array: MatArray<'a, $rs>) -> Result<Self> {
                    let dims = mat_array.dims.iter().map(|&d| d as usize).collect();
                    numeric(name.into(), dims, mat_array.data.to_vec())
                }
            }

            /// a column vector
            #[cfg(feature = "nalgebra")]
            impl<'a> MayBeFrom<nalgebra::DVector<$rs>> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, vector: nalgebra::DVector<$rs>) -> Result<Self> {
                    MayBeFrom::<&nalgebra::DVector<$rs>>::maybe_from(name, &vector)
                }
            }
            /// a column vector
            #[cfg(feature = "nalgebra")]
            impl<'a> MayBeFrom<&nalgebra::DVector<$rs>> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, vector: &nalgebra::DVector<$rs>) -> Result<Self> {
                    numeric(name.into(), vec![vector.len(), 1], vector.as_slice().to_vec())
                }
            }
            #[cfg(feature = "nalgebra")]
            impl<'a> MayBeFrom<nalgebra::DMatrix<$rs>> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, matrix: nalgebra::DMatrix<$rs>) -> Result<Self> {
                    Ok(Mat::new(name, &matrix))
                }
            }
            #[cfg(feature = "nalgebra")]
            from_value!(&nalgebra::DMatrix<$rs>);

            #[cfg(feature = "faer")]
            impl<'a> MayBeFrom<faer::mat::MatRef<'a, $rs>> for Mat<'a> {
                fn maybe_from<S: Into<String>>(name: S, matrix: faer::mat::MatRef<'a, $rs>) -> Result<Self> {
                    let data = (0..matrix.ncols())
                        .flat_map(|j| (0..matrix.nrows()).map(move |i| matrix[(i, j)]))
                        .collect();
                    numeric(name.into(), vec![matrix.nrows(), matrix.ncols()], data)
                }
            }
            #[cfg(feature = "faer")]
            from_value!(&faer::mat::Mat<$rs>);
		)+
    };
}

maybe_from! { f64, f32, i8, i16, i32, i64, u8, u16, u32, u64 }

from_value! {
    bool, &[bool], Vec<bool>,
    &str, String, &String,
    &[&str], Vec<&str>, Vec<String>, &[String],
    Value,
    crate::pure::Sparse,
    crate::pure::StringArray,
}

impl<'a> MayBeFrom<&Vec<&str>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, data: &Vec<&str>) -> Result<Self> {
        Ok(Mat::new(name, data.as_slice()))
    }
}
impl<'a> MayBeFrom<&Vec<String>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, data: &Vec<String>) -> Result<Self> {
        Ok(Mat::new(name, data.as_slice()))
    }
}
impl<'a> MayBeFrom<Vec<&String>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, data: Vec<&String>) -> Result<Self> {
        let data: Vec<&str> = data.iter().map(|s| s.as_str()).collect();
        Ok(Mat::new(name, data))
    }
}

/// A 1x1 structure, one [Mat] per field
impl<'a> MayBeFrom<Vec<Mat<'a>>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, fields: Vec<Mat<'a>>) -> Result<Self> {
        let fields: VecArray = fields.into_iter().map(|mat| vec![mat]).collect();
        <Mat<'a> as MayBeFrom<VecArray<'a>>>::maybe_from(name, fields)
    }
}
/// A 1xN structure array: one vector of N [Mat]s per field
type VecArray<'a> = Vec<Vec<Mat<'a>>>;
impl<'a> MayBeFrom<VecArray<'a>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, fields: VecArray<'a>) -> Result<Self> {
        let name = name.into();
        let nel = fields.first().ok_or(MatioError::NoFields)?.len();
        if fields.iter().any(|f| f.len() != nel) {
            return Err(MatioError::FieldSize(fields.iter().map(Vec::len).collect()));
        }
        let names: Vec<String> = fields
            .iter()
            .map(|f| f.first().map(|m| m.name.clone()).unwrap_or_default())
            .collect();
        // element-major, like MATLAB
        let mut columns: Vec<_> = fields.into_iter().map(Vec::into_iter).collect();
        let mut values: Vec<Value> = Vec::with_capacity(nel * columns.len());
        for _ in 0..nel {
            values.extend(columns.iter_mut().map(|c| c.next().unwrap().into_value()));
        }
        // checks the field names
        let value = Struct::array(vec![1, nel], names, values)
            .map_err(|e| MatioError::from_pure(&name, e))?;
        Ok(Mat::new(name, value))
    }
}

type MatIterator<'a> = Vec<Box<dyn Iterator<Item = Mat<'a>>>>;
impl<'a> MayBeFrom<MatIterator<'a>> for Mat<'a> {
    fn maybe_from<S: Into<String>>(name: S, field_iter: MatIterator<'a>) -> Result<Self> {
        let fields: VecArray = field_iter
            .into_iter()
            .map(|f| f.collect::<Vec<_>>())
            .collect();
        <Mat<'a> as MayBeFrom<VecArray<'a>>>::maybe_from(name, fields)
    }
}
