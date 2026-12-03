//! Cross-checks of the pure-Rust reader and writer against MATLAB-written files and matio

use matio_rs::pure::{self, Class, Value};
use tempfile::NamedTempFile;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

/// Checks every variable of `tests/data/gen.m` (`-v6`, `-v7` and `-v7.3` files)
fn check_matlab_file(file: &str) {
    let f = pure::MatFile::load(format!("{DATA}/{file}")).unwrap();
    if file.contains("v73") {
        assert!(f.header().starts_with("MATLAB 7.3 MAT-file"));
    } else {
        assert!(f.header().starts_with("MATLAB 5.0 MAT-file"));
    }

    assert_eq!(f.var::<f64>("d").unwrap(), std::f64::consts::PI);
    assert_eq!(f.var::<Vec<f64>>("v").unwrap(), [3., 1., 4., 1., 6.]);
    let m = f.get("m").unwrap();
    assert_eq!(m.dims(), [2, 3]);
    assert_eq!(f.var::<Vec<f64>>("m").unwrap(), [1., 2., 3., 4., 5., 6.]);
    let a3 = f.get("a3").unwrap();
    assert_eq!(a3.dims(), [3, 4, 2]);
    assert_eq!(f.var::<Vec<i32>>("a3").unwrap(), (0..24).collect::<Vec<_>>());
    assert_eq!(f.var::<f32>("s1").unwrap(), 2.5);
    assert_eq!(f.var::<Vec<i8>>("i8").unwrap(), [-1, 2, -3]);
    assert_eq!(f.var::<Vec<u64>>("u64").unwrap(), [0, u64::MAX]);
    assert_eq!(f.var::<Vec<f64>>("small").unwrap(), [1., 2., 3.]);

    // complex
    let z = f.get("z").unwrap().as_numeric().unwrap();
    assert!(z.is_complex());
    assert_eq!(*z.real(), pure::Data::Double(vec![1., 3.]));
    assert_eq!(*z.imag().unwrap(), pure::Data::Double(vec![2., -4.]));
    assert!(f.var::<Vec<f64>>("z").is_err());

    // logical
    let b = f.get("b").unwrap().as_numeric().unwrap();
    assert!(b.is_logical());
    assert_eq!(f.var::<Vec<u8>>("b").unwrap(), [1, 0, 1]);

    // chars
    assert_eq!(f.var::<String>("str").unwrap(), "qwerty");
    let utf = f.var::<String>("utf").unwrap();
    if file.contains("v6") {
        // -v6 stores 8-bit chars: MATLAB substitutes characters above U+00FF
        assert!(utf.starts_with("héllo "), "{utf}");
    } else {
        assert_eq!(utf, "héllo €");
    }
    assert_eq!(f.var::<Vec<String>>("chm").unwrap(), ["abc", "def"]);
    assert!(f.var::<String>("chm").is_err());

    // cell
    assert_eq!(f.var::<Vec<String>>("c").unwrap(), ["cogito", "ergo sum"]);

    // empty
    let e = f.get("e").unwrap();
    assert!(e.is_empty());
    assert_eq!(f.var::<Vec<f64>>("e").unwrap(), Vec::<f64>::new());

    // struct
    let st = f.get("st").unwrap();
    assert_eq!(st.as_struct().unwrap().fields(), ["fa", "fb", "nested"]);
    let fa: f64 = st.field("fa").unwrap()[0].try_into().unwrap();
    assert_eq!(fa, 123.);
    let fb: Vec<i32> = st.field("fb").unwrap()[0].try_into().unwrap();
    assert_eq!(fb, [0, 1, 2, 3, 4]);
    let x: String = st.field("nested").unwrap()[0].field("x").unwrap()[0]
        .try_into()
        .unwrap();
    assert_eq!(x, "deep");

    // struct array
    let sa = f.get("sa").unwrap().as_struct().unwrap();
    assert_eq!(sa.len(), 3);
    let k: Vec<f64> = sa
        .field("k")
        .unwrap()
        .into_iter()
        .map(|v| f64::try_from(v).unwrap())
        .collect();
    assert_eq!(k, [1., 2., 3.]);
    assert_eq!(f64::try_from(sa.get(1, "k").unwrap()).unwrap(), 2.);

    // not decoded yet, but must not break loading
    assert_eq!(f.get("sp").unwrap().class(), Class::Sparse);
}

#[test]
fn matlab_v7_compressed() {
    check_matlab_file("matlab_v7.mat");
    let f = pure::MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    assert!(matches!(
        f.get("fh"),
        Some(Value::Unsupported {
            class: Class::Function | Class::Opaque | Class::Object,
            ..
        })
    ));
}

#[test]
fn matlab_v6_uncompressed() {
    check_matlab_file("matlab_v6.mat");
}

#[cfg(feature = "v73")]
#[test]
fn matlab_v73_hdf5() {
    check_matlab_file("matlab_v73.mat");
}

#[cfg(not(feature = "v73"))]
#[test]
fn matlab_v73_needs_feature() {
    let err = pure::MatFile::load(format!("{DATA}/matlab_v73.mat")).unwrap_err();
    assert!(matches!(err, pure::Error::Unsupported(_)), "{err}");
}

#[test]
fn variable_errors() {
    let f = pure::MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    assert!(matches!(f.var::<f64>("nope"), Err(pure::Error::NotFound(_))));
    assert!(matches!(
        f.var::<f64>("v"),
        Err(pure::Error::Variable { .. })
    ));
    assert!(f.var::<i32>("d").is_err());
}

/// Reads variables with the matio C library
mod matio {
    use std::{ffi::CString, path::Path, slice};

    /// A copy of a matio variable
    pub struct Var {
        /// bindgen's type for C enums: `u32` on Linux, `i32` with MSVC
        pub class: ffi::matio_classes,
        pub dims: Vec<usize>,
        pub bytes: Vec<u8>,
    }
    impl Var {
        unsafe fn copy(v: *const ffi::matvar_t) -> Self {
            assert!(!v.is_null());
            unsafe {
                let v = &*v;
                let bytes = if v.data.is_null() {
                    vec![]
                } else {
                    slice::from_raw_parts(v.data as *const u8, v.nbytes).to_vec()
                };
                Var {
                    class: v.class_type,
                    dims: slice::from_raw_parts(v.dims, v.rank as usize).to_vec(),
                    bytes,
                }
            }
        }
        /// The data as native-endian values
        pub fn values<T: Copy, const N: usize>(&self, from: fn([u8; N]) -> T) -> Vec<T> {
            assert_eq!(self.bytes.len() % N, 0);
            self.bytes
                .chunks_exact(N)
                .map(|c| from(c.try_into().unwrap()))
                .collect()
        }
        /// Char data (matio converts UTF-16 to native-endian code units)
        pub fn string(&self) -> String {
            assert_eq!(self.class, ffi::matio_classes_MAT_C_CHAR);
            String::from_utf16(&self.values(u16::from_ne_bytes)).unwrap()
        }
    }

    /// Reads the variable `name`, and optionally its cell `cell` or field `field` of element 0
    pub fn read(path: &Path, name: &str, cell: Option<i32>, field: Option<&str>) -> Var {
        let path = CString::new(path.to_str().unwrap()).unwrap();
        let name = CString::new(name).unwrap();
        unsafe {
            let mat = ffi::Mat_Open(path.as_ptr(), ffi::mat_acc_MAT_ACC_RDONLY as i32);
            assert!(!mat.is_null(), "matio can't open the file");
            let var = ffi::Mat_VarRead(mat, name.as_ptr());
            assert!(!var.is_null(), "matio can't read {name:?}");
            let part = match (cell, field) {
                (Some(i), _) => ffi::Mat_VarGetCell(var, i),
                (_, Some(f)) => {
                    let f = CString::new(f).unwrap();
                    ffi::Mat_VarGetStructFieldByName(var, f.as_ptr(), 0)
                }
                _ => var,
            };
            let copy = Var::copy(part);
            ffi::Mat_VarFree(var);
            ffi::Mat_Close(mat);
            copy
        }
    }
}

/// Files written by [matio_rs::MatFile] are read identically by matio and the pure reader
#[test]
fn matio_cross_check() {
    #[derive(Debug, Default, PartialEq, matio_rs::MatIO)]
    struct Rec {
        a: f64,
        b: Vec<u32>,
        t: String,
    }
    let rec = Rec {
        a: 1.5,
        b: vec![7, 8],
        t: "ok".into(),
    };
    let file = NamedTempFile::new().unwrap();
    let data: Vec<i16> = (0..24).collect();
    matio_rs::MatFile::save(&file)
        .unwrap()
        .var("a", 1i8)
        .unwrap()
        .var("b", 2f32)
        .unwrap()
        .var("c", &vec![3u16; 3])
        .unwrap()
        .var("d", "qwerty")
        .unwrap()
        .var("e", (1.2f64, 3.45f64, 6.789f64))
        .unwrap()
        .var("f", vec!["cogito", "ergo sum"])
        .unwrap()
        .var("g", "héllo € 🦀")
        .unwrap()
        .var("s", &rec)
        .unwrap()
        .array("h", &data, vec![3, 4, 2])
        .unwrap();

    let path = file.path();
    let read = |name: &str| matio::read(path, name, None, None);
    let p = pure::MatFile::load(&file).unwrap();
    assert_eq!(
        p.names().collect::<Vec<_>>(),
        ["a", "b", "c", "d", "e", "f", "g", "s", "h"]
    );

    // matio
    let a = read("a");
    assert_eq!((a.class, &a.dims[..]), (ffi::matio_classes_MAT_C_INT8, &[1, 1][..]));
    assert_eq!(a.values(i8::from_ne_bytes), [1]);
    assert_eq!(read("b").values(f32::from_ne_bytes), [2.]);
    let c = read("c");
    assert_eq!((c.class, &c.dims[..]), (ffi::matio_classes_MAT_C_UINT16, &[1, 3][..]));
    assert_eq!(c.values(u16::from_ne_bytes), [3; 3]);
    assert_eq!(read("d").string(), "qwerty");
    assert_eq!(read("e").values(f64::from_ne_bytes), [1.2, 3.45, 6.789]);
    assert_eq!(read("f").class, ffi::matio_classes_MAT_C_CELL);
    assert_eq!(matio::read(path, "f", Some(1), None).string(), "ergo sum");
    let g = read("g");
    assert_eq!(g.string(), "héllo € 🦀");
    // stored as UTF-16 code units, like MATLAB: 🦀 is a surrogate pair
    assert_eq!(g.dims, [1, 10]);
    assert_eq!(read("s").class, ffi::matio_classes_MAT_C_STRUCT);
    let field = |f: &str| matio::read(path, "s", None, Some(f));
    assert_eq!(field("a").values(f64::from_ne_bytes), [1.5]);
    assert_eq!(field("b").values(u32::from_ne_bytes), [7, 8]);
    assert_eq!(field("t").string(), "ok");
    let h = read("h");
    assert_eq!(h.dims, [3, 4, 2]);
    assert_eq!(h.values(i16::from_ne_bytes), data);

    // and back
    let m = matio_rs::MatFile::load(&file).unwrap();
    assert_eq!(m.var::<_, Rec>("s").unwrap(), rec);
    assert_eq!(m.var::<_, Vec<i16>>("h").unwrap(), data);
    assert_eq!(p.var::<String>("g").unwrap(), "héllo € 🦀");
}

#[cfg(feature = "nalgebra")]
#[test]
fn nalgebra_matrix() {
    let f = pure::MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    let m: nalgebra::DMatrix<f64> = f.var("m").unwrap();
    assert_eq!(m.shape(), (2, 3));
    assert_eq!(m[(1, 2)], 6.);
    assert!(f.var::<nalgebra::DMatrix<i32>>("a3").is_err());
}
