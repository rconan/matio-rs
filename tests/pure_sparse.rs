//! Sparse arrays in the pure-Rust reader and writer
#![cfg(feature = "pure")]

use matio_rs::pure::{self, Class, Compression, Data, MatFile, Sparse, Value};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

const NAMES: [&str; 8] = [
    "sp_real",
    "sp_complex",
    "sp_logical",
    "sp_empty",
    "sp_zero",
    "sp_rand",
    "sp_int",
    "sp_slack",
];

/// Checks each sparse variable against its dense copy `<name>_full` (see gen_sparse.m)
fn check_fixture(file: &str) {
    let f = MatFile::load(format!("{DATA}/{file}")).unwrap();
    for name in NAMES {
        let s: Sparse = f.var(name).unwrap_or_else(|e| panic!("{file} {name}: {e}"));
        let full = f.get(&format!("{name}_full")).unwrap();
        assert_eq!(s.dims(), full.dims(), "{file} {name}");
        let full = full.as_numeric().unwrap();
        let real = match full.real() {
            Data::Double(x) => x.clone(),
            Data::UInt8(x) => x.iter().map(|&b| b as f64).collect(), // logical
            d => panic!("{name}_full: unexpected {:?}", d.class()),
        };
        assert_eq!(s.to_dense(), real, "{file} {name}");
        assert_eq!(s.is_logical(), full.is_logical(), "{file} {name}");
        assert_eq!(s.is_complex(), full.is_complex(), "{file} {name}");
        if let (Some(im), Some(Data::Double(full_im))) = (s.imag(), full.imag()) {
            let mut dense = vec![0.; s.nrows() * s.ncols()];
            for ((i, j, _), v) in s.triplets().zip(im) {
                dense[i + j * s.nrows()] = *v;
            }
            assert_eq!(&dense, full_im, "{file} {name} imaginary part");
        }
        // every stored entry is nonzero (in its real or imaginary part)
        let im = s.imag().map(<[f64]>::to_vec).unwrap_or(vec![0.; s.nnz()]);
        let nonzero = s.real().iter().zip(&im).filter(|&(&re, &im)| re != 0. || im != 0.);
        assert_eq!(s.nnz(), nonzero.count(), "{file} {name}");
    }
}

#[test]
fn matlab_v7_fixture() {
    check_fixture("matlab_sparse.mat");
}

#[test]
fn matlab_v6_fixture() {
    check_fixture("matlab_sparse_v6.mat");
}

#[test]
fn fixture_details() {
    let f = MatFile::load(format!("{DATA}/matlab_sparse.mat")).unwrap();
    let s: Sparse = f.var("sp_real").unwrap();
    assert_eq!(s.dims(), [3, 4]);
    assert_eq!(s.col_ptrs(), [0, 2, 3, 3, 4]);
    assert_eq!(s.row_indices(), [0, 2, 1, 2]);
    assert_eq!(s.real(), [1.5, -2., 3., 4.]);
    assert_eq!(
        s.triplets().collect::<Vec<_>>(),
        [(0, 0, 1.5), (2, 0, -2.), (1, 1, 3.), (2, 3, 4.)]
    );
    // allocated but unused entries are dropped
    let slack: Sparse = f.var("sp_slack").unwrap();
    assert_eq!(slack.nnz(), 1);
    assert_eq!(slack.triplets().collect::<Vec<_>>(), [(1, 2, 7.)]);
    // and the sparse matrix of the main fixture
    let m = MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    assert_eq!(m.get("sp").unwrap().class(), Class::Sparse);
    assert_eq!(m.var::<Sparse>("sp").unwrap().to_dense(), [1., 0., 0., 2.]);
}

/// Every sparse fixture survives a write and read back, in both compressions
#[test]
fn round_trip() {
    let f = MatFile::load(format!("{DATA}/matlab_sparse.mat")).unwrap();
    let mut copy = MatFile::new();
    for name in NAMES {
        copy.insert(name, f.get(name).unwrap().clone()).unwrap();
    }
    copy.insert("built", Sparse::new(2, 2, [(1, 0, 5.)]).unwrap())
        .unwrap();
    for compression in [Compression::Zlib, Compression::None] {
        let bytes = copy.clone().compression(compression).to_bytes().unwrap();
        let r = MatFile::from_bytes(&bytes).unwrap();
        for (name, value) in copy.iter() {
            assert_eq!(r.get(name).unwrap(), value, "{compression:?} {name}");
        }
    }
}

#[test]
fn constructors() {
    // duplicates are summed and zeros dropped, like MATLAB's sparse()
    let s = Sparse::new(3, 2, [(2, 1, 1.), (0, 0, 2.), (2, 1, 3.), (1, 0, 0.), (0, 1, 1.), (0, 1, -1.)])
        .unwrap();
    assert_eq!(s.triplets().collect::<Vec<_>>(), [(0, 0, 2.), (2, 1, 4.)]);
    assert_eq!(s.col_ptrs(), [0, 1, 2]);
    assert_eq!(s.to_dense(), [2., 0., 0., 0., 0., 4.]);

    let c = Sparse::complex(2, 2, [(0, 1, 1., 2.), (1, 1, 0., -1.)]).unwrap();
    assert!(c.is_complex());
    assert_eq!(c.imag().unwrap(), [2., -1.]);

    let l = Sparse::logical(2, 2, [(1, 1), (1, 1), (0, 0)]).unwrap();
    assert!(l.is_logical());
    assert_eq!(l.real(), [1., 1.]);

    let e = Sparse::new(0, 0, []).unwrap();
    assert_eq!((e.dims(), e.nnz(), e.col_ptrs()), (&[0, 0][..], 0, &[0][..]));

    let csc = Sparse::from_csc(2, 2, vec![0, 1, 2], vec![1, 0], vec![3., 4.]).unwrap();
    assert_eq!(csc.to_dense(), [0., 3., 4., 0.]);

    // validation
    let err = |r: pure::Result<Sparse>| matches!(r, Err(pure::Error::Sparse(_)));
    assert!(err(Sparse::new(2, 2, [(2, 0, 1.)])));
    assert!(err(Sparse::from_csc(2, 2, vec![0, 1], vec![0], vec![1.])));
    assert!(err(Sparse::from_csc(2, 2, vec![0, 2, 1], vec![0, 1], vec![1., 1.])));
    assert!(err(Sparse::from_csc(2, 2, vec![0, 2, 2], vec![1, 0], vec![1., 1.])));
    assert!(err(Sparse::from_csc(2, 2, vec![0, 1, 1], vec![2], vec![1.])));
    assert!(err(Sparse::from_csc(2, 2, vec![0, 1, 1], vec![0], vec![])));
}

#[test]
fn not_sparse() {
    let v = Value::from(vec![1f64, 2.]);
    assert!(matches!(
        Sparse::try_from(&v),
        Err(pure::Error::TypeMismatch { .. })
    ));
}

#[cfg(feature = "serde")]
#[test]
fn serde_reads_dense() {
    let f = MatFile::load(format!("{DATA}/matlab_sparse.mat")).unwrap();
    let real: Vec<f64> = f.deserialize("sp_real").unwrap();
    assert_eq!(real, [1.5, 0., -2., 0., 3., 0., 0., 0., 0., 0., 0., 4.]);
    let logical: Vec<bool> = f.deserialize("sp_logical").unwrap();
    assert_eq!(logical, [true, false, false, false, false, true]);
    assert!(f.deserialize::<Vec<f64>>("sp_complex").is_err());
}

/// MATLAB refuses to load a sparse array whose allocated size (nzmax) is 0
#[test]
fn empty_sparse_allocates_one_entry() {
    let bytes = MatFile::new()
        .with("e", Sparse::new(3, 4, []).unwrap())
        .unwrap()
        .compression(Compression::None)
        .to_bytes()
        .unwrap();
    // 128-byte header, miMATRIX tag, array flags tag, then [flags, nzmax]
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(word(144) & 0xff, 5, "sparse class");
    assert_eq!(word(148), 1, "nzmax");
}
