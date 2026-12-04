//! MATLAB tables (gen_table.m)

use matio_rs::pure::{Compression, MatFile, Numeric, StringArray, Table, Value, Version};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

fn load(file: &str) -> MatFile {
    MatFile::load(format!("{DATA}/{file}")).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn table<'a>(f: &'a MatFile, name: &str) -> &'a Table {
    f.get(name)
        .unwrap_or_else(|| panic!("{name} not found"))
        .as_table()
        .unwrap_or_else(|| panic!("{name} is not a table"))
}

/// Every table of gen_table.m
fn check(f: &MatFile) {
    let t1 = table(f, "t1");
    assert_eq!((t1.dims(), t1.names()), (&[3, 2][..], &["x".to_string(), "n".into()][..]));
    assert_eq!(Vec::<f64>::try_from(t1.column("x").unwrap()).unwrap(), [1., 2., 3.]);
    assert_eq!(Vec::<i16>::try_from(t1.column("n").unwrap()).unwrap(), [4, 5, 6]);
    assert!(t1.row_names().is_empty());
    assert_eq!((t1.description(), t1.units()), (None, vec![]));

    let t2 = table(f, "t2");
    assert_eq!(t2.names(), ["chars", "strs", "flag", "pair"]);
    assert_eq!(Vec::<String>::try_from(t2.column("chars").unwrap()).unwrap(), ["ab", "c"]);
    // a string column: an object nested in the table
    let strs = t2.column("strs").unwrap().as_string().unwrap();
    assert_eq!((strs.dims(), strs.strings()), (&[2, 1][..], &[Some("s1".into()), Some("s2".into())][..]));
    assert!(t2.column("flag").unwrap().as_numeric().unwrap().is_logical());
    let pair = t2.column("pair").unwrap();
    assert_eq!(pair.dims(), [2, 2]);
    assert_eq!(Vec::<f64>::try_from(pair).unwrap(), [1., 3., 2., 4.]);

    let t3 = table(f, "t3");
    assert_eq!(t3.row_names(), ["r1", "r2"]);
    assert_eq!(Vec::<f64>::try_from(t3.column("v").unwrap()).unwrap(), [10., 20.]);

    // an empty table: its data property is the class default
    let t4 = table(f, "t4");
    assert_eq!((t4.dims(), t4.columns().len()), (&[0, 0][..], 0));

    let t5 = table(f, "t5");
    assert_eq!(t5.description().as_deref(), Some("with metadata"));
    assert_eq!(t5.units(), ["m", ""]);

    let tc = f.get("tc").unwrap().as_cell().unwrap();
    assert_eq!(tc.cells()[0], Value::Table(t1.clone()));
}

#[test]
fn matlab_v7() {
    check(&load("matlab_table_v7.mat"));
    check_one(&load("matlab_table1_v7.mat"));
}

fn check_one(f: &MatFile) {
    assert_eq!(table(f, "t1").dims(), [3, 2]);
}

#[cfg(feature = "v73")]
#[test]
fn matlab_v73() {
    let (a, b) = (load("matlab_table_v7.mat"), load("matlab_table_v73.mat"));
    check(&b);
    for (name, value) in a.iter() {
        assert_eq!(b.get(name).unwrap(), value, "{name}");
    }
}

fn versions() -> Vec<(Version, Compression)> {
    let mut v = vec![(Version::V7, Compression::Zlib), (Version::V7, Compression::None)];
    if cfg!(feature = "v73") {
        v.push((Version::V73, Compression::None));
    }
    v
}

fn built() -> Table {
    Table::new([
        ("a", Numeric::new(vec![3, 1], vec![1i32, 2, 3]).unwrap().into()),
        (
            "s",
            StringArray::new(vec![3, 1], vec![Some("x".into()), None, Some("🦀".into())])
                .unwrap()
                .into(),
        ),
        (
            "c",
            Value::Cell(matio_rs::pure::Cell::new(vec![3, 1], vec!["p".into(), 2f64.into(), "r".into()]).unwrap()),
        ),
    ])
    .unwrap()
    .with_row_names(["one", "two", "three"])
    .unwrap()
}

#[test]
fn round_trip() {
    let mut f = load("matlab_table_v7.mat");
    f.insert("built", built()).unwrap();
    f.insert("strings", StringArray::row(["next", "to"])).unwrap();
    for (version, compression) in versions() {
        let bytes = f.clone().version(version).compression(compression).to_bytes().unwrap();
        let r = MatFile::from_bytes(&bytes).unwrap();
        for (name, value) in f.iter() {
            let back = r.get(name).unwrap();
            match (value, back) {
                // tables built in Rust come back with MATLAB's default metadata
                (Value::Table(a), Value::Table(b)) if name == "built" => {
                    assert_eq!((a.names(), a.columns(), a.row_names()), (b.names(), b.columns(), b.row_names()));
                }
                _ => assert_eq!(back, value, "{version:?} {compression:?} {name}"),
            }
        }
    }
}

#[test]
fn constructors() {
    let t = built();
    assert_eq!(t.dims(), [3, 3]);
    let column: Value = Numeric::new(vec![2, 1], vec![1f64, 2.]).unwrap().into();
    assert!(Table::new([("a", column), ("b", Value::from(1f64))]).is_err(), "different row counts");
    assert!(Table::new([("a", Value::from(1f64)), ("a", Value::from(2f64))]).is_err(), "duplicate names");
    assert!(built().with_row_names(["only one"]).is_err());
    assert_eq!(Table::new::<&str>([]).unwrap().dims(), [0, 0]);
}

#[cfg(feature = "serde")]
#[test]
fn serde() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Row {
        x: f64,
        n: i16,
    }
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Columns {
        x: Vec<f64>,
        n: Vec<i16>,
    }
    let f = load("matlab_table_v7.mat");
    let rows: Vec<Row> = f.deserialize("t1").unwrap();
    assert_eq!(rows, [Row { x: 1., n: 4 }, Row { x: 2., n: 5 }, Row { x: 3., n: 6 }]);
    let cols: Columns = f.deserialize("t1").unwrap();
    assert_eq!(cols, Columns { x: vec![1., 2., 3.], n: vec![4, 5, 6] });
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Mixed {
        chars: String,
        strs: String,
        flag: bool,
        pair: Vec<f64>,
    }
    let mixed: Vec<Mixed> = f.deserialize("t2").unwrap();
    assert_eq!(mixed[1], Mixed { chars: "c".into(), strs: "s2".into(), flag: false, pair: vec![3., 4.] });
}
