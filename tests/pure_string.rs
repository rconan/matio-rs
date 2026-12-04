//! MATLAB `string` arrays (gen_string.m)

use matio_rs::pure::{Class, Compression, MatFile, StringArray, Struct, Value, Version};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

fn load(file: &str) -> MatFile {
    MatFile::load(format!("{DATA}/{file}")).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn strings(f: &MatFile, name: &str) -> (Vec<usize>, Vec<Option<String>>) {
    let s = f
        .get(name)
        .unwrap_or_else(|| panic!("{name} not found"))
        .as_string()
        .unwrap_or_else(|| panic!("{name} is not a string array"));
    (s.dims().to_vec(), s.strings().to_vec())
}

fn some(s: &[&str]) -> Vec<Option<String>> {
    s.iter().map(|s| Some(s.to_string())).collect()
}

/// Every variable of gen_string.m
fn check(f: &MatFile) {
    assert_eq!(strings(f, "s1"), (vec![1, 1], some(&["hello"])));
    // column-major
    assert_eq!(strings(f, "s2"), (vec![2, 2], some(&["a", "déf", "bc", "🦀"])));
    assert_eq!(strings(f, "s3"), (vec![1, 1], vec![None]));
    assert_eq!(strings(f, "s4"), (vec![0, 3], vec![]));
    assert_eq!(strings(f, "s5"), (vec![1, 1], some(&[""])));
    assert_eq!(
        strings(f, "s6"),
        (vec![1, 3], vec![Some("x".into()), None, Some("z".into())])
    );
    let sc = f.get("sc").unwrap().as_cell().unwrap();
    assert_eq!(String::try_from(&sc.cells()[0]).unwrap(), "in cell");
    assert_eq!(f64::try_from(&sc.cells()[1]).unwrap(), 1.);
    let ss = f.get("ss").unwrap();
    assert_eq!(String::try_from(ss.field("name").unwrap()[0]).unwrap(), "field");
    let sa: Vec<String> = f
        .get("sa")
        .unwrap()
        .field("t")
        .unwrap()
        .into_iter()
        .map(|v| String::try_from(v).unwrap())
        .collect();
    assert_eq!(sa, ["one", "two"]);
    assert_eq!(f.get("ch").unwrap().class(), Class::Char);
    // conversions
    assert_eq!(f.var::<String>("s1").unwrap(), "hello");
    assert_eq!(f.var::<Vec<String>>("s2").unwrap(), ["a", "déf", "bc", "🦀"]);
    assert!(f.var::<String>("s2").is_err(), "not a scalar");
    assert!(f.var::<String>("s3").is_err(), "<missing>");
    assert!(f.var::<Vec<String>>("s6").is_err(), "<missing>");
    assert_eq!(f.var::<StringArray>("s6").unwrap().strings().len(), 3);
}

#[test]
fn matlab_v7() {
    check(&load("matlab_string_v7.mat"));
}

#[cfg(feature = "v73")]
#[test]
fn matlab_v73() {
    let (a, b) = (load("matlab_string_v7.mat"), load("matlab_string_v73.mat"));
    check(&b);
    for (name, value) in a.iter() {
        assert_eq!(b.get(name).unwrap(), value, "{name}");
    }
}

/// Strings in a file with another class of object, a datetime
#[test]
fn mixed_objects() {
    let mut files = vec!["matlab_string_mixed_v7.mat"];
    if cfg!(feature = "v73") {
        files.push("matlab_string_mixed_v73.mat");
    }
    for file in files {
        let f = load(file);
        assert_eq!(f.var::<String>("s1").unwrap(), "hello", "{file}");
        assert_eq!(f.var::<Vec<String>>("s2").unwrap().len(), 4, "{file}");
        // datetime(2020, 1, 2)
        let dt = f.get("dt").unwrap().as_datetime().unwrap();
        assert_eq!(dt.millis(), [1_577_923_200_000.], "{file}");
    }
}

fn versions() -> Vec<(Version, Compression)> {
    let mut v = vec![
        (Version::V7, Compression::Zlib),
        (Version::V7, Compression::None),
    ];
    if cfg!(feature = "v73") {
        v.push((Version::V73, Compression::None));
    }
    v
}

#[test]
fn round_trip() {
    let mut f = load("matlab_string_v7.mat");
    f.insert("built", StringArray::row(["α", "β"])).unwrap();
    f.insert(
        "nested",
        Struct::from_fields([
            ("s", Value::from(StringArray::scalar("deep"))),
            (
                "c",
                Value::Cell(
                    matio_rs::pure::Cell::row(vec![StringArray::scalar("in").into(), 1f64.into()]),
                ),
            ),
        ])
        .unwrap(),
    )
    .unwrap();
    for (version, compression) in versions() {
        let bytes = f
            .clone()
            .version(version)
            .compression(compression)
            .to_bytes()
            .unwrap();
        let r = MatFile::from_bytes(&bytes).unwrap();
        for (name, value) in f.iter() {
            assert_eq!(r.get(name).unwrap(), value, "{version:?} {compression:?} {name}");
        }
    }
    // files without strings have no subsystem
    let plain = MatFile::new().with("x", 1f64).unwrap().to_bytes().unwrap();
    assert_eq!(plain[116..124], [0; 8]);
}

#[test]
fn legacy_api() {
    let m = matio_rs::MatFile::load(format!("{DATA}/matlab_string_v7.mat")).unwrap();
    let s1: String = m.var("s1").unwrap();
    assert_eq!(s1, "hello");
    let s2: Vec<String> = m.var("s2").unwrap();
    assert_eq!(s2, ["a", "déf", "bc", "🦀"]);
    // appending variables can't write the subsystem that strings need
    let file = tempfile::NamedTempFile::new().unwrap();
    let w = matio_rs::MatFile::save(&file).unwrap();
    assert!(w.var("s", StringArray::scalar("no")).is_err());
}

#[cfg(feature = "serde")]
#[test]
fn serde() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Fields {
        name: String,
        n: u32,
    }
    let f = load("matlab_string_v7.mat");
    assert_eq!(
        f.deserialize::<Fields>("ss").unwrap(),
        Fields {
            name: "field".into(),
            n: 2
        }
    );
    let s6: Vec<Option<String>> = f.deserialize("s6").unwrap();
    assert_eq!(s6, [Some("x".into()), None, Some("z".into())]);
    let s2: Vec<String> = f.deserialize("s2").unwrap();
    assert_eq!(s2, ["a", "déf", "bc", "🦀"]);
}
