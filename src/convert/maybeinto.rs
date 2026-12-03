use crate::{
    Mat, MatioError, Result,
    pure::{Sparse, StringArray, Value},
};

/// Convert a [Mat] variable into a Rust data type
pub trait MayBeInto<T> {
    fn maybe_into(self) -> Result<T>;
}

/// Rust types with a conversion from a [Value]
macro_rules! maybe_into {
    ( $( $(#[$attr:meta])* $t:ty ),+ $(,)? ) => {
	    $(
        $(#[$attr])*
        impl<'a> MayBeInto<$t> for &Mat<'a> {
            fn maybe_into(self) -> Result<$t> {
                <$t>::try_from(self.value()?).map_err(|e| MatioError::from_pure(&self.name, e))
            }
        }
        $(#[$attr])*
        impl<'a> MayBeInto<$t> for Mat<'a> {
            fn maybe_into(self) -> Result<$t> {
                (&self).maybe_into()
            }
        }
		)+
    };
}

macro_rules! numeric {
    ( $( $rs:ty ),+ ) => {
        $(
        maybe_into! {
            $rs,
            Vec<$rs>,
            #[cfg(feature = "nalgebra")]
            nalgebra::DMatrix<$rs>,
            #[cfg(feature = "faer")]
            faer::mat::Mat<$rs>,
        }
        )+
    };
}

numeric! { f64, f32, i8, i16, i32, i64, u8, u16, u32, u64 }

maybe_into! { String, Vec<String>, Sparse, StringArray }

impl<'a> MayBeInto<Mat<'a>> for Mat<'a> {
    fn maybe_into(self) -> Result<Mat<'a>> {
        Ok(self)
    }
}

impl<'a> MayBeInto<Value> for Mat<'a> {
    fn maybe_into(self) -> Result<Value> {
        Ok(self.into_value())
    }
}
