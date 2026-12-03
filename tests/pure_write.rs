//! Tests of the pure-Rust writer against the pure-Rust reader and matio
#![cfg(feature = "pure")]

use matio_rs::pure::{self, Cell, Compression, MatFile, Numeric, Struct, Value};
use tempfile::NamedTempFile;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

/// Every supported variable of the MATLAB fixtures survives a write and read back
#[test]
fn rewrite_matlab_fixtures() {
    for file in ["matlab_v7.mat", "matlab_v6.mat"] {
        let original = MatFile::load(format!("{DATA}/{file}")).unwrap();
        let mut copy = MatFile::new();
        for (name, value) in original.iter() {
            if !matches!(value, Value::Unsupported { .. }) {
                copy.insert(name, value.clone()).unwrap();
            }
        }
        for compression in [Compression::Zlib, Compression::None] {
            let bytes = copy.clone().compression(compression).to_bytes().unwrap();
            let reread = MatFile::from_bytes(&bytes).unwrap();
            assert_eq!(
                reread.names().collect::<Vec<_>>(),
                copy.names().collect::<Vec<_>>()
            );
            for (name, value) in copy.iter() {
                assert_eq!(
                    reread.get(name).unwrap(),
                    value,
                    "{file} {compression:?}: {name}"
                );
            }
        }
    }
}

#[test]
fn compression_shrinks() {
    let f = MatFile::new().with("z", vec![0f64; 10_000]).unwrap();
    let raw = f.clone().compression(Compression::None).to_bytes().unwrap();
    let zip = f.to_bytes().unwrap();
    assert!(raw.len() > 80_000 && zip.len() < 1_000, "{} {}", raw.len(), zip.len());
}

/// Files written by the pure writer are read by matio
#[test]
fn matio_reads_pure_files() {
    for compression in [Compression::Zlib, Compression::None] {
        let file = NamedTempFile::new().unwrap();
        let data: Vec<i16> = (0..24).collect();
        MatFile::new()
            .with("a", 1i8)
            .unwrap()
            .with("b", 2f32)
            .unwrap()
            .with("c", vec![3u16; 3])
            .unwrap()
            .with("d", "qwerty")
            .unwrap()
            .with("e", vec![1.2f64, 3.45, 6.789])
            .unwrap()
            .with("f", vec!["cogito", "ergo sum"])
            .unwrap()
            .with("g", "héllo € 🦀")
            .unwrap()
            .with("h", Numeric::new(vec![3, 4, 2], data.clone()).unwrap())
            .unwrap()
            .with(
                "s",
                Struct::from_fields([
                    ("a", Value::from(1.5f64)),
                    ("b", Value::from(vec![7u32, 8])),
                ])
                .unwrap(),
            )
            .unwrap()
            .with("u", u64::MAX)
            .unwrap()
            .compression(compression)
            .save(&file)
            .unwrap();

        let m = matio_rs::MatFile::load(&file).unwrap();
        assert_eq!(m.var::<_, i8>("a").unwrap(), 1);
        assert_eq!(m.var::<_, f32>("b").unwrap(), 2.);
        assert_eq!(m.var::<_, Vec<u16>>("c").unwrap(), [3, 3, 3]);
        assert_eq!(m.var::<_, String>("d").unwrap(), "qwerty");
        assert_eq!(m.var::<_, Vec<f64>>("e").unwrap(), [1.2, 3.45, 6.789]);
        assert_eq!(m.var::<_, Vec<String>>("f").unwrap(), ["cogito", "ergo sum"]);
        assert_eq!(m.var::<_, String>("g").unwrap(), "héllo € 🦀");
        let h: matio_rs::Mat = m.var("h").unwrap();
        assert_eq!(h.dims(), [3, 4, 2]);
        assert_eq!(matio_rs::MayBeInto::<Vec<i16>>::maybe_into(h).unwrap(), data);
        let s: matio_rs::Mat = m.var("s").unwrap();
        let a: f64 = matio_rs::MayBeInto::maybe_into(s.field("a").unwrap()[0]).unwrap();
        assert_eq!(a, 1.5);
        let b: Vec<u32> = matio_rs::MayBeInto::maybe_into(s.field("b").unwrap()[0]).unwrap();
        assert_eq!(b, [7, 8]);
        assert_eq!(m.var::<_, u64>("u").unwrap(), u64::MAX);
    }
}

#[test]
fn values_round_trip() {
    let crab = "a🦀b";
    let f = MatFile::new()
        .with("t", true)
        .unwrap()
        .with("l", vec![true, false])
        .unwrap()
        .with(
            "z",
            Numeric::complex(vec![1, 2], vec![1f32, 3.], vec![2f32, -4.]).unwrap(),
        )
        .unwrap()
        .with("empty", Numeric::new(vec![0, 0], Vec::<f64>::new()).unwrap())
        .unwrap()
        .with("es", "")
        .unwrap()
        .with("crab", crab)
        .unwrap()
        .with(
            "nested",
            Cell::new(
                vec![2, 1],
                vec![
                    Value::from(1u8),
                    Cell::row(vec![Value::from("deep"), Value::from(vec![1i64, -2])]).into(),
                ],
            )
            .unwrap(),
        )
        .unwrap()
        .with(
            "sa",
            Struct::array(
                vec![1, 2],
                vec!["k".into(), "v".into()],
                vec![1f64.into(), "one".into(), 2f64.into(), "two".into()],
            )
            .unwrap(),
        )
        .unwrap()
        .with("nofields", Struct::array(vec![1, 1], vec![], vec![]).unwrap())
        .unwrap();
    let r = MatFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
    for (name, value) in f.iter() {
        assert_eq!(r.get(name).unwrap(), value, "{name}");
    }
    assert!(r.get("t").unwrap().as_numeric().unwrap().is_logical());
    assert_eq!(r.var::<String>("crab").unwrap(), crab);
    assert_eq!(r.get("crab").unwrap().dims(), [1, 4]);
    let sa = r.get("sa").unwrap().as_struct().unwrap();
    assert_eq!(String::try_from(sa.get(1, "v").unwrap()).unwrap(), "two");
}

#[test]
fn insert_replaces() {
    let mut f = MatFile::new();
    f.insert("a", 1f64).unwrap().insert("b", 2f64).unwrap();
    f.insert("a", 3f64).unwrap();
    assert_eq!(f.names().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(f.var::<f64>("a").unwrap(), 3.);
    assert!(f.remove("a").is_some());
    assert_eq!(f.names().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn errors() {
    let mut f = MatFile::new();
    for bad in ["", "1a", "_a", "a-b", "é", &"a".repeat(64)] {
        assert!(
            matches!(f.insert(bad, 1f64), Err(pure::Error::InvalidName(_))),
            "{bad:?}"
        );
    }
    assert!(f.insert("a".repeat(63), 1f64).is_ok());
    assert!(matches!(
        Numeric::new(vec![2, 2], vec![1f64; 3]),
        Err(pure::Error::Dims { .. })
    ));
    assert!(matches!(
        Numeric::new(vec![4], vec![1f64; 4]),
        Err(pure::Error::Dims { .. })
    ));
    assert!(Numeric::complex(vec![1, 1], vec![1f64], vec![1f32]).is_err());
    assert!(Struct::from_fields([("a", 1f64), ("a", 2f64)]).is_err());
    assert!(Struct::from_fields([("bad name", 1f64)]).is_err());

    // unsupported classes read from MATLAB can't be written
    let m = MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    let fh = m.get("fh").unwrap().clone();
    assert!(matches!(fh, Value::Unsupported { .. }));
    let f = MatFile::new().with("fh", fh).unwrap();
    assert!(matches!(f.to_bytes(), Err(pure::Error::Unsupported(_))));
}

#[cfg(feature = "nalgebra")]
#[test]
fn nalgebra_round_trip() {
    let m = nalgebra::DMatrix::from_iterator(3, 2, 0..6);
    let f = MatFile::new().with("m", &m).unwrap();
    let r = MatFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(r.get("m").unwrap().dims(), [3, 2]);
    assert_eq!(r.var::<nalgebra::DMatrix<i32>>("m").unwrap(), m);
}

#[cfg(feature = "faer")]
#[test]
fn faer_round_trip() {
    let m = faer::mat::Mat::<f64>::from_fn(2, 3, |i, j| (i * 10 + j) as f64);
    let f = MatFile::new().with("m", &m).unwrap();
    let r = MatFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(r.get("m").unwrap().dims(), [2, 3]);
    assert_eq!(r.var::<faer::mat::Mat<f64>>("m").unwrap(), m);
}
