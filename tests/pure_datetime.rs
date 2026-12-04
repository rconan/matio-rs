//! MATLAB datetime arrays (gen_datetime.m)

use matio_rs::pure::{Compression, DateTime, MatFile, Table, Value, Version};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");

fn load(file: &str) -> MatFile {
    MatFile::load(format!("{DATA}/{file}")).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn dt<'a>(f: &'a MatFile, name: &str) -> &'a DateTime {
    f.get(name)
        .unwrap_or_else(|| panic!("{name} not found"))
        .as_datetime()
        .unwrap_or_else(|| panic!("{name} is not a datetime"))
}

/// Every variable of gen_datetime.m, against the values MATLAB printed (posixtime * 1000)
fn check(f: &MatFile) {
    let d1 = dt(f, "d1");
    assert_eq!((d1.dims(), d1.millis()), (&[1, 1][..], &[1_577_934_245_250.][..]));
    assert_eq!((d1.time_zone(), d1.format(), d1.fraction()), ("", "", None));
    // column-major
    let d2 = dt(f, "d2");
    assert_eq!(d2.dims(), [2, 2]);
    assert_eq!(d2.millis(), [1610712000000., 1615809600000., 1613390400000., 1618488000000.]);
    // sub-millisecond precision
    let d3 = dt(f, "d3");
    assert_eq!(d3.time_zone(), "UTC");
    assert_eq!(d3.millis(), [1_656_633_599_123.456_8]);
    let fraction = d3.fraction().unwrap()[0];
    assert!((fraction - 1.89e-6).abs() < 1e-8, "{fraction}");
    // a zoned datetime is stored in UTC
    let d4 = dt(f, "d4");
    assert_eq!((d4.time_zone(), d4.millis()), ("America/New_York", &[1_656_590_400_000.][..]));
    let d5 = dt(f, "d5");
    assert_eq!(d5.millis()[0], 946_684_800_000.);
    assert!(d5.millis()[1].is_nan(), "NaT");
    let d6 = dt(f, "d6");
    assert_eq!((d6.format(), d6.millis()), ("yyyy-MM-dd HH:mm:ss", &[-14_182_940_000.][..]));
    let d7 = dt(f, "d7");
    assert_eq!((d7.dims(), d7.millis().len()), (&[0, 1][..], 0));
    // nested
    let dc = f.get("dc").unwrap().as_cell().unwrap();
    assert_eq!(dc.cells()[0], Value::DateTime(d1.clone()));
    assert_eq!(*f.get("ds").unwrap().field("when").unwrap()[0], Value::DateTime(d1.clone()));
    let t = f.get("dt").unwrap().as_table().unwrap();
    assert_eq!(t.column("t").unwrap().as_datetime().unwrap().millis(), [1577836800000., 1577923200000.]);
}

#[test]
fn matlab_v7() {
    check(&load("matlab_datetime_v7.mat"));
    assert_eq!(dt(&load("matlab_datetime1_v7.mat"), "d1").millis(), [1_577_934_245_250.]);
}

#[cfg(feature = "v73")]
#[test]
fn matlab_v73() {
    let (a, b) = (load("matlab_datetime_v7.mat"), load("matlab_datetime_v73.mat"));
    check(&b);
    for (name, value) in a.iter() {
        // NaN != NaN: compare d5 by bits
        if name == "d5" {
            let bits = |v: &Value| v.as_datetime().unwrap().millis().iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(b.get(name).unwrap()), bits(value));
            continue;
        }
        assert_eq!(b.get(name).unwrap(), value, "{name}");
    }
}

#[test]
fn round_trip() {
    let mut f = load("matlab_datetime_v7.mat");
    f.remove("d5"); // NaN != NaN; checked below
    f.insert("built", DateTime::new(vec![1, 3], vec![0., 1e12, -1.5]).unwrap().with_time_zone("Europe/Paris").with_format("yyyy-MM-dd")).unwrap();
    f.insert(
        "tab",
        Table::new([("when", DateTime::new(vec![2, 1], vec![1., 2.]).unwrap().into()), ("n", Value::Numeric(matio_rs::pure::Numeric::new(vec![2, 1], vec![3f64, 4.]).unwrap()))]).unwrap(),
    )
    .unwrap();
    f.insert("nat", DateTime::scalar(f64::NAN)).unwrap();
    let mut versions = vec![(Version::V7, Compression::Zlib), (Version::V7, Compression::None)];
    if cfg!(feature = "v73") {
        versions.push((Version::V73, Compression::None));
    }
    for (version, compression) in versions {
        let bytes = f.clone().version(version).compression(compression).to_bytes().unwrap();
        let r = MatFile::from_bytes(&bytes).unwrap();
        for (name, value) in f.iter() {
            let back = r.get(name).unwrap();
            match (name, value, back) {
                ("nat", _, Value::DateTime(t)) => assert!(t.millis()[0].is_nan()),
                // tables built in Rust come back with MATLAB's default metadata
                ("tab", Value::Table(a), Value::Table(b)) => assert_eq!(a.columns(), b.columns()),
                _ => assert_eq!(back, value, "{version:?} {compression:?} {name}"),
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn serde() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Row {
        x: f64,
        t: f64,
    }
    let f = load("matlab_datetime_v7.mat");
    let millis: f64 = f.deserialize("d1").unwrap();
    assert_eq!(millis, 1_577_934_245_250.);
    let d2: Vec<f64> = f.deserialize("d2").unwrap();
    assert_eq!(d2.len(), 4);
    let rows: Vec<Row> = f.deserialize("dt").unwrap();
    assert_eq!(rows[1], Row { x: 2., t: 1577923200000. });
}
