//! MATLAB v7.3 (HDF5) files: MATLAB-written fixtures and round trips
#![cfg(feature = "v73")]

use matio_rs::pure::{Class, Compression, MatFile, Sparse, Struct, Value, Version};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

fn load(file: &str) -> MatFile {
    MatFile::load(format!("{DATA}/{file}")).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// MATLAB saved the same variables as -v7 and -v7.3: both must read identically
fn same_as_v7(v7: &str, v73: &str) {
    let (a, b) = (load(v7), load(v73));
    assert_eq!(a.file_version(), Version::V7);
    assert_eq!(b.file_version(), Version::V73);
    assert!(b.header().starts_with("MATLAB 7.3 MAT-file"), "{}", b.header());
    let mut names: Vec<&str> = a.names().collect();
    names.sort();
    assert_eq!(b.names().collect::<Vec<_>>(), names, "v7.3 variables are in name order");
    for name in names {
        let (x, y) = (a.get(name).unwrap(), b.get(name).unwrap());
        if let Value::Unsupported { class, .. } = x {
            assert!(matches!(y, Value::Unsupported { .. }), "{name}: {class} read from v7.3");
        } else {
            assert_eq!(x, y, "{name}");
        }
    }
}

#[test]
fn main_fixture() {
    same_as_v7("matlab_v7.mat", "matlab_v73.mat");
    let fh = load("matlab_v73.mat");
    assert!(matches!(
        fh.get("fh"),
        Some(Value::Unsupported {
            class: Class::Function,
            ..
        })
    ));
}

#[test]
fn sparse_fixture() {
    same_as_v7("matlab_sparse.mat", "matlab_sparse_v73.mat");
}

/// Empty arrays of every kind, nested cells and structs, struct arrays, complex integers
#[test]
fn edge_cases() {
    same_as_v7("matlab_extra_v7.mat", "matlab_extra_v73.mat");
    let f = load("matlab_extra_v73.mat");
    assert_eq!(f.get("e30").unwrap().dims(), [3, 0]);
    assert_eq!(f.get("ecell").unwrap().dims(), [0, 2]);
    assert_eq!(f.get("estruct").unwrap().as_struct().unwrap().fields(), ["a"]);
    assert_eq!(f.get("c3").unwrap().dims(), [2, 2, 2]);
}

/// Every fixture variable survives a v7.3 write and read back
#[test]
fn round_trip() {
    for file in [
        "matlab_v7.mat",
        "matlab_sparse.mat",
        "matlab_extra_v7.mat",
    ] {
        let mut f = load(file);
        f.remove("fh"); // can't be written
        // compression is ignored for v7.3 files
        for compression in [Compression::Zlib, Compression::None] {
            let bytes = f
                .clone()
                .version(Version::V73)
                .compression(compression)
                .to_bytes()
                .unwrap();
            let r = MatFile::from_bytes(&bytes).unwrap();
            assert_eq!(r.file_version(), Version::V73);
            assert_eq!(r.names().count(), f.names().count(), "{file}");
            for (name, value) in f.iter() {
                assert_eq!(r.get(name).unwrap(), value, "{file} {compression:?} {name}");
            }
        }
    }
}

/// Values only Rust builds
#[test]
fn built_values() {
    let big: Vec<f64> = (0..10_000).map(|x| (x % 7) as f64).collect();
    let f = MatFile::new()
        .with("emoji", "🦀 ok")
        .unwrap()
        .with("big", big.clone())
        .unwrap()
        .with("nested", vec!["a", "bc"])
        .unwrap()
        .with(
            "s",
            Struct::from_fields([("x", Value::from(1.5f64)), ("c", Value::from(vec!["p", "q"]))])
                .unwrap(),
        )
        .unwrap()
        .with("sp", Sparse::new(4, 4, [(3, 0, 2.), (1, 2, -1.)]).unwrap())
        .unwrap()
        .version(Version::V73);
    let bytes = f.to_bytes().unwrap();
    // HDF5 1.8 format (version 2 superblock, after the 512-byte userblock), which MATLAB loads
    assert_eq!(&bytes[512..520], b"\x89HDF\r\n\x1a\n");
    assert_eq!(bytes[520], 2);
    let r = MatFile::from_bytes(&bytes).unwrap();
    assert_eq!(r.var::<String>("emoji").unwrap(), "🦀 ok");
    assert_eq!(r.get("emoji").unwrap().dims(), [1, 5]);
    assert_eq!(r.var::<Vec<f64>>("big").unwrap(), big);
    for (name, value) in f.iter() {
        assert_eq!(r.get(name).unwrap(), value, "{name}");
    }
    // a loaded v7.3 file is saved back as v7.3, unless told otherwise
    let again = r.clone().to_bytes().unwrap();
    assert_eq!(MatFile::from_bytes(&again).unwrap().file_version(), Version::V73);
    let v7 = r.version(Version::V7).to_bytes().unwrap();
    assert_eq!(MatFile::from_bytes(&v7).unwrap().file_version(), Version::V7);
}

#[test]
fn unsupported_values_are_rejected() {
    let f = load("matlab_v7.mat");
    let fh = f.get("fh").unwrap().clone();
    let err = MatFile::new()
        .with("fh", fh)
        .unwrap()
        .version(Version::V73)
        .to_bytes()
        .unwrap_err();
    assert!(err.to_string().contains("fh"), "{err}");
}

/// The legacy API reads v7.3 files too
#[test]
fn legacy_api() {
    let m = matio_rs::MatFile::load(format!("{DATA}/matlab_v73.mat")).unwrap();
    let v: Vec<f64> = m.var("v").unwrap();
    assert_eq!(v, [3., 1., 4., 1., 6.]);
    let utf: String = m.var("utf").unwrap();
    assert_eq!(utf, "héllo €");
    let fb: Vec<i32> = matio_rs::MayBeInto::maybe_into(
        m.read("st").unwrap().field("fb").unwrap()[0],
    )
    .unwrap();
    assert_eq!(fb, [0, 1, 2, 3, 4]);
}
