//! Cross-checks of the pure-Rust reader against MATLAB-written files and against matio
#![cfg(feature = "pure")]

use matio_rs::pure::{self, Class, Value};
use tempfile::NamedTempFile;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

/// Checks every variable of `tests/data/gen.m` (`-v6` and `-v7` files)
fn check_matlab_file(file: &str) {
    let f = pure::MatFile::load(format!("{DATA}/{file}")).unwrap();
    assert!(f.header().starts_with("MATLAB 5.0 MAT-file"));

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

#[test]
fn matlab_v73_rejected() {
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

/// Files written by matio are read identically by matio and the pure reader
#[test]
fn matio_roundtrip() {
    #[derive(Debug, Default, matio_rs::MatIO)]
    struct Rec {
        a: f64,
        b: Vec<u32>,
    }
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
        .var("g", "héllo €")
        .unwrap()
        .var("s", &Rec { a: 1.5, b: vec![7, 8] })
        .unwrap()
        .array("h", &data, vec![3, 4, 2])
        .unwrap();

    let m = matio_rs::MatFile::load(&file).unwrap();
    let p = pure::MatFile::load(&file).unwrap();
    assert_eq!(
        p.names().collect::<Vec<_>>(),
        ["a", "b", "c", "d", "e", "f", "g", "s", "h"]
    );

    macro_rules! same {
        ($name:expr, $t:ty) => {
            assert_eq!(
                m.var::<_, $t>($name).unwrap(),
                p.var::<$t>($name).unwrap(),
                "variable {}",
                $name
            );
        };
    }
    same!("a", i8);
    same!("b", f32);
    same!("c", Vec<u16>);
    same!("d", String);
    same!("e", Vec<f64>);
    same!("f", Vec<String>);
    // "g" (non-ASCII) is not compared: the matio writer sets the char dims to the UTF-8
    // byte length while matio counts code points, so it writes bytes past the string end
    // and the file content differs from what matio reads back.
    same!("h", Vec<i16>);
    assert_eq!(p.get("h").unwrap().dims(), [3, 4, 2]);

    let s: Rec = m.var("s").unwrap();
    let ps = p.get("s").unwrap();
    assert_eq!(f64::try_from(ps.field("a").unwrap()[0]).unwrap(), s.a);
    assert_eq!(Vec::<u32>::try_from(ps.field("b").unwrap()[0]).unwrap(), s.b);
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
