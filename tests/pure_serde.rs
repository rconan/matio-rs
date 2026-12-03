//! serde support of the pure-Rust reader and writer
#![cfg(feature = "serde")]

use matio_rs::pure::{self, Class, MatFile, Value, from_value, to_value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Shape {
    Empty,
    Circle(f64),
    Rect { w: f64, h: f64 },
    Line(Point, Point),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Unit;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Meters(f64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Everything {
    flag: bool,
    flags: Vec<bool>,
    count: u32,
    big: u64,
    neg: i8,
    ratio: f32,
    values: Vec<f64>,
    ints: Vec<i16>,
    name: String,
    initial: char,
    names: Vec<String>,
    unicode: String,
    some: Option<f64>,
    none: Option<f64>,
    unit: Unit,
    meters: Meters,
    pair: (f64, String),
    nested: Vec<Vec<f64>>,
    points: Vec<Point>,
    origin: Point,
    map: BTreeMap<String, u8>,
    shapes: Vec<Shape>,
    empty: Vec<f64>,
}

fn everything() -> Everything {
    Everything {
        flag: true,
        flags: vec![true, false, true],
        count: 42,
        big: u64::MAX,
        neg: -7,
        ratio: 0.5,
        values: vec![1., 2.5, -3.],
        ints: vec![-1, 0, 1],
        name: "matio".into(),
        initial: 'é',
        names: vec!["cogito".into(), "ergo sum".into()],
        unicode: "héllo € 🦀".into(),
        some: Some(1.5),
        none: None,
        unit: Unit,
        meters: Meters(3.5),
        pair: (2., "two".into()),
        nested: vec![vec![1., 2.], vec![3.]],
        points: vec![Point { x: 0., y: 1. }, Point { x: 2., y: 3. }],
        origin: Point { x: 0., y: 0. },
        map: [("a".to_string(), 1), ("b".to_string(), 2)].into(),
        shapes: vec![
            Shape::Empty,
            Shape::Circle(1.),
            Shape::Rect { w: 2., h: 3. },
            Shape::Line(Point { x: 0., y: 0. }, Point { x: 1., y: 1. }),
        ],
        empty: vec![],
    }
}

#[test]
fn round_trip_through_file() {
    let e = everything();
    let mut f = MatFile::new();
    f.serialize("e", &e).unwrap();
    let r = MatFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(r.deserialize::<Everything>("e").unwrap(), e);
}

/// What each Rust type looks like on the MATLAB side
#[test]
fn matlab_representation() {
    let v = to_value(&everything()).unwrap();
    let s = v.as_struct().unwrap();
    let field = |name: &str| s.get(0, name).unwrap();
    let class_dims = |name: &str| (field(name).class(), field(name).dims().to_vec());

    assert_eq!(class_dims("flag"), (Class::UInt8, vec![1, 1]));
    assert!(field("flag").as_numeric().unwrap().is_logical());
    assert_eq!(class_dims("flags"), (Class::UInt8, vec![1, 3]));
    assert!(field("flags").as_numeric().unwrap().is_logical());
    assert_eq!(class_dims("count"), (Class::UInt32, vec![1, 1]));
    assert_eq!(class_dims("values"), (Class::Double, vec![1, 3]));
    assert_eq!(class_dims("ints"), (Class::Int16, vec![1, 3]));
    assert_eq!(class_dims("name"), (Class::Char, vec![1, 5]));
    // UTF-16 code units, like MATLAB
    assert_eq!(class_dims("unicode"), (Class::Char, vec![1, 10]));
    assert_eq!(class_dims("names"), (Class::Cell, vec![1, 2]));
    assert_eq!(class_dims("none"), (Class::Double, vec![0, 0]));
    assert_eq!(class_dims("unit"), (Class::Double, vec![0, 0]));
    assert_eq!(class_dims("meters"), (Class::Double, vec![1, 1]));
    assert_eq!(class_dims("pair"), (Class::Cell, vec![1, 2]));
    assert_eq!(class_dims("nested"), (Class::Cell, vec![1, 2]));
    assert_eq!(class_dims("points"), (Class::Struct, vec![1, 2]));
    assert_eq!(field("points").as_struct().unwrap().fields(), ["x", "y"]);
    assert_eq!(class_dims("origin"), (Class::Struct, vec![1, 1]));
    assert_eq!(field("map").as_struct().unwrap().fields(), ["a", "b"]);
    assert_eq!(class_dims("empty"), (Class::Double, vec![0, 0]));

    // enums: unit variants are names, others are {Variant: data}
    let shapes = field("shapes").as_cell().unwrap();
    assert_eq!(String::try_from(&shapes.cells()[0]).unwrap(), "Empty");
    assert_eq!(shapes.cells()[1].as_struct().unwrap().fields(), ["Circle"]);
    let rect = shapes.cells()[2].field("Rect").unwrap()[0];
    assert_eq!(rect.as_struct().unwrap().fields(), ["w", "h"]);
    assert_eq!(
        shapes.cells()[3].field("Line").unwrap()[0].class(),
        Class::Struct // two Points: a 1x2 struct array
    );
}

/// The MATLAB fixture, read straight into Rust types
#[derive(Debug, Deserialize)]
struct Fixture {
    d: f64,
    v: Vec<f64>,
    m: Vec<f64>,
    a3: Vec<i32>,
    s1: f32,
    #[serde(rename = "i8")]
    int8: Vec<i8>,
    #[serde(rename = "u64")]
    uint64: Vec<u64>,
    /// MATLAB doubles holding integers convert exactly
    small: Vec<u8>,
    b: Vec<bool>,
    #[serde(rename = "str")]
    text: String,
    utf: String,
    chm: Vec<String>,
    c: Vec<String>,
    e: Option<Vec<f64>>,
    st: St,
    sa: Vec<K>,
    /// not in the file
    missing: Option<f64>,
}
#[derive(Debug, Deserialize)]
struct St {
    fa: u32,
    fb: Vec<i32>,
    nested: Nested,
}
#[derive(Debug, Deserialize)]
struct Nested {
    x: String,
}
#[derive(Debug, Deserialize)]
struct K {
    k: u8,
}

#[test]
fn read_matlab_fixture() {
    let f: Fixture = MatFile::load(format!("{DATA}/matlab_v7.mat"))
        .unwrap()
        .to_serde()
        .unwrap();
    assert_eq!(f.d, std::f64::consts::PI);
    assert_eq!(f.v, [3., 1., 4., 1., 6.]);
    assert_eq!(f.m, [1., 2., 3., 4., 5., 6.]);
    assert_eq!(f.a3, (0..24).collect::<Vec<_>>());
    assert_eq!(f.s1, 2.5);
    assert_eq!(f.int8, [-1, 2, -3]);
    assert_eq!(f.uint64, [0, u64::MAX]);
    assert_eq!(f.small, [1, 2, 3]);
    assert_eq!(f.b, [true, false, true]);
    assert_eq!(f.text, "qwerty");
    assert_eq!(f.utf, "héllo €");
    assert_eq!(f.chm, ["abc", "def"]);
    assert_eq!(f.c, ["cogito", "ergo sum"]);
    assert_eq!(f.e, None);
    assert_eq!(f.st.fa, 123);
    assert_eq!(f.st.fb, [0, 1, 2, 3, 4]);
    assert_eq!(f.st.nested.x, "deep");
    assert_eq!(f.sa.iter().map(|k| k.k).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(f.missing, None);
}

#[test]
fn whole_file_from_struct() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Out {
        time: Vec<f64>,
        label: String,
        origin: Point,
    }
    let out = Out {
        time: vec![0., 0.1, 0.2],
        label: "run 1".into(),
        origin: Point { x: 1., y: 2. },
    };
    let f = MatFile::from_serde(&out).unwrap();
    assert_eq!(f.names().collect::<Vec<_>>(), ["time", "label", "origin"]);
    let r = MatFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(r.to_serde::<Out>().unwrap(), out);
    assert!(MatFile::from_serde(&1f64).is_err());
}

#[test]
fn errors() {
    let not_exact = |v: Value| from_value::<u8>(v).unwrap_err();
    assert!(matches!(not_exact(2.5f64.into()), pure::Error::Serde(_)));
    assert!(matches!(not_exact(300f64.into()), pure::Error::Serde(_)));
    assert!(matches!(not_exact((-1i32).into()), pure::Error::Serde(_)));
    assert!(matches!(
        from_value::<f64>(vec![1f64, 2.].into()),
        Err(pure::Error::Scalar(2))
    ));
    assert!(matches!(
        from_value::<String>(1f64.into()),
        Err(pure::Error::TypeMismatch { .. })
    ));
    assert!(from_value::<char>("ab".into()).is_err());

    let m = MatFile::load(format!("{DATA}/matlab_v7.mat")).unwrap();
    assert!(matches!(
        m.deserialize::<Vec<f64>>("z"),
        Err(pure::Error::Variable { .. })
    ));
    // missing required field
    #[derive(Debug, Deserialize)]
    struct Needs {
        #[allow(dead_code)]
        nope: f64,
    }
    assert!(m.to_serde::<Needs>().is_err());

    // field names must be valid MATLAB names
    let mut bad = BTreeMap::new();
    bad.insert("not valid", 1f64);
    assert!(matches!(to_value(&bad), Err(pure::Error::InvalidName(_))));
    let mut int_keys = BTreeMap::new();
    int_keys.insert(1, 1f64);
    assert!(matches!(to_value(&int_keys), Err(pure::Error::Serde(_))));
}
