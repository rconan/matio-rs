//! Level-5 MAT-file encoder
//!
//! Files are always written little-endian, with char data as UTF-16 code units
//! (`miUTF16`), like MATLAB does.

use super::mcos::{Builder, CellValue};
use super::parse::{
    FLAG_COMPLEX, FLAG_LOGICAL, MI_COMPRESSED, MI_DOUBLE, MI_INT8, MI_INT16, MI_INT32, MI_INT64,
    MI_MATRIX, MI_SINGLE, MI_UINT8, MI_UINT16, MI_UINT32, MI_UINT64, MI_UTF16,
};
use super::value::{Char, Class, Data, Numeric, Value};
use super::{Compression, Error, Result, check_name};

const HEADER_LEN: usize = 128;
use flate2::write::ZlibEncoder;
use std::io::Write;

fn class_code(class: Class) -> Result<u32> {
    Ok(match class {
        Class::Cell => 1,
        Class::Struct => 2,
        Class::Char => 4,
        Class::Sparse => 5,
        Class::Double => 6,
        Class::Single => 7,
        Class::Int8 => 8,
        Class::UInt8 => 9,
        Class::Int16 => 10,
        Class::UInt16 => 11,
        Class::Int32 => 12,
        Class::UInt32 => 13,
        Class::Int64 => 14,
        Class::UInt64 => 15,
        class => return Err(Error::Unsupported(format!("writing {class} arrays"))),
    })
}

fn len32(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::TooLarge(n))
}

/// Appends a data element, padded to 8 bytes
///
/// Payloads of 1 to 4 bytes use the small data element format; an empty payload
/// can't, since a zero byte count would make the tag read as a regular one.
fn element(out: &mut Vec<u8>, mi: u32, data: &[u8]) -> Result<()> {
    if (1..=4).contains(&data.len()) {
        out.extend(((data.len() as u32) << 16 | mi).to_le_bytes());
        out.extend(data);
        out.resize(out.len() + 4 - data.len(), 0);
    } else {
        out.extend(mi.to_le_bytes());
        out.extend(len32(data.len())?.to_le_bytes());
        out.extend(data);
        out.resize(out.len() + (8 - data.len() % 8) % 8, 0);
    }
    Ok(())
}

pub(super) fn data_bytes(data: &Data) -> (u32, Vec<u8>) {
    macro_rules! le {
        ($v:expr, $mi:expr) => {
            ($mi, $v.iter().flat_map(|x| x.to_le_bytes()).collect())
        };
    }
    match data {
        Data::Double(v) => le!(v, MI_DOUBLE),
        Data::Single(v) => le!(v, MI_SINGLE),
        Data::Int8(v) => le!(v, MI_INT8),
        Data::UInt8(v) => le!(v, MI_UINT8),
        Data::Int16(v) => le!(v, MI_INT16),
        Data::UInt16(v) => le!(v, MI_UINT16),
        Data::Int32(v) => le!(v, MI_INT32),
        Data::UInt32(v) => le!(v, MI_UINT32),
        Data::Int64(v) => le!(v, MI_INT64),
        Data::UInt64(v) => le!(v, MI_UINT64),
    }
}

/// The UTF-16 code units of a char array, and its dimensions counted in code units
///
/// MATLAB counts chars in UTF-16 code units: a row whose length was given in Unicode
/// characters is resized to its number of code units.
pub(super) fn char_units(c: &Char) -> Result<(Vec<usize>, Vec<u16>)> {
    let units: Vec<u16> = c
        .chars()
        .iter()
        .collect::<String>()
        .encode_utf16()
        .collect();
    let dims = c.dims();
    let dims = if dims.iter().product::<usize>() == units.len() {
        dims.to_vec()
    } else if dims.len() == 2 && dims[0] <= 1 {
        vec![1, units.len()]
    } else {
        return Err(Error::Dims {
            dims: dims.to_vec(),
            len: units.len(),
        });
    };
    Ok((dims, units))
}

/// Encodes the payload of a `miMATRIX` element
fn matrix(name: &str, value: &Value, objs: &Builder) -> Result<Vec<u8>> {
    encode(name, value, objs, false)
}

/// Encodes the payload of a `miMATRIX` element; objects in the subsystem (`raw`) are plain
/// `uint32` references, elsewhere they are wrapped as opaque objects
fn encode(name: &str, value: &Value, objs: &Builder, raw: bool) -> Result<Vec<u8>> {
    if let Value::String(_) | Value::Table(_) = value {
        if raw {
            return encode(name, &objs.reference(value), objs, raw);
        }
        let class = if value.as_table().is_some() {
            "table"
        } else {
            "string"
        };
        return opaque(name, class, &matrix("", &objs.reference(value), objs)?);
    }
    let mut out = Vec::new();

    // array flags
    let mut flags = class_code(value.class())?;
    let (complex, logical) = match value {
        Value::Numeric(n) => (n.is_complex(), n.is_logical()),
        Value::Sparse(s) => (s.is_complex(), s.is_logical()),
        _ => (false, false),
    };
    if complex {
        flags |= FLAG_COMPLEX;
    }
    if logical {
        flags |= FLAG_LOGICAL;
    }
    // the second word is the allocated number of entries of a sparse array; MATLAB
    // allocates at least 1 and refuses to load an nzmax of 0
    let nzmax = match value {
        Value::Sparse(s) => len32(s.nnz().max(1))?,
        _ => 0,
    };
    element(
        &mut out,
        MI_UINT32,
        &[flags.to_le_bytes(), nzmax.to_le_bytes()].concat(),
    )?;

    let (dims, units) = match value.as_char() {
        Some(c) => {
            let (dims, units) = char_units(c)?;
            (dims, Some(units))
        }
        None => (value.dims().to_vec(), None),
    };
    if dims.len() < 2 {
        return Err(Error::Rank(dims.len()));
    }
    let dims = dims
        .iter()
        .map(|&d| {
            i32::try_from(d)
                .map(i32::to_le_bytes)
                .map_err(|_| Error::TooLarge(d))
        })
        .collect::<Result<Vec<_>>>()?
        .concat();
    element(&mut out, MI_INT32, &dims)?;

    element(&mut out, MI_INT8, name.as_bytes())?;

    match value {
        Value::Numeric(n) => {
            let (mi, re) = data_bytes(n.real());
            element(&mut out, mi, &re)?;
            if let Some(imag) = n.imag() {
                let (mi, im) = data_bytes(imag);
                element(&mut out, mi, &im)?;
            }
        }
        Value::Char(_) => {
            let bytes: Vec<u8> = units
                .unwrap_or_default()
                .iter()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            element(&mut out, MI_UTF16, &bytes)?;
        }
        Value::Cell(c) => {
            for v in c.cells() {
                element(&mut out, MI_MATRIX, &encode("", v, objs, raw)?)?;
            }
        }
        Value::Struct(s) => {
            for f in s.fields() {
                check_name(f)?;
            }
            // each name is NUL-terminated in a fixed-length slot
            let len = s.fields().iter().map(String::len).max().unwrap_or(0) + 1;
            element(&mut out, MI_INT32, &(len as i32).to_le_bytes())?;
            let mut names = vec![0u8; len * s.fields().len()];
            for (slot, f) in names.chunks_mut(len).zip(s.fields()) {
                slot[..f.len()].copy_from_slice(f.as_bytes());
            }
            element(&mut out, MI_INT8, &names)?;
            for v in &s.values {
                element(&mut out, MI_MATRIX, &encode("", v, objs, raw)?)?;
            }
        }
        Value::Sparse(s) => {
            let int32 = |v: &[usize]| -> Result<Vec<u8>> {
                v.iter()
                    .map(|&i| {
                        i32::try_from(i)
                            .map(i32::to_le_bytes)
                            .map_err(|_| Error::TooLarge(i))
                    })
                    .collect::<Result<Vec<_>>>()
                    .map(|b| b.concat())
            };
            element(&mut out, MI_INT32, &int32(s.row_indices())?)?;
            element(&mut out, MI_INT32, &int32(s.col_ptrs())?)?;
            let doubles =
                |v: &[f64]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
            if s.is_logical() {
                element(&mut out, MI_UINT8, &vec![1u8; s.nnz()])?;
            } else {
                element(&mut out, MI_DOUBLE, &doubles(s.real()))?;
            }
            if let Some(imag) = s.imag() {
                element(&mut out, MI_DOUBLE, &doubles(imag))?;
            }
        }
        Value::String(_) | Value::Table(_) => unreachable!("written as an object"),
        Value::Unsupported { .. } => unreachable!("rejected by class_code"),
    }
    Ok(out)
}

pub(crate) fn header() -> [u8; 128] {
    header_for(0x0100, "MATLAB 5.0 MAT-file", "")
}

/// The 128-byte header of a MAT-file `version` (0x0100: Level 5, 0x0200: v7.3)
pub(super) fn header_for(version: u16, kind: &str, suffix: &str) -> [u8; 128] {
    let text = format!(
        "{kind}, Platform: {}, Created by: matio-rs v{} (pure Rust){suffix}",
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION")
    );
    let mut h = [b' '; 128];
    let n = text.len().min(116);
    h[..n].copy_from_slice(&text.as_bytes()[..n]);
    // subsystem data offset: none
    h[116..124].fill(0);
    h[124..126].copy_from_slice(&version.to_le_bytes());
    // endian indicator "MI" written as a little-endian u16
    h[126..128].copy_from_slice(b"IM");
    h
}

/// Encodes an object of a MATLAB class: its data is the encoded `miMATRIX` payload `data`
fn opaque(name: &str, class: &str, data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    element(&mut out, MI_UINT32, &[17u32.to_le_bytes(), [0; 4]].concat())?;
    element(&mut out, MI_INT8, name.as_bytes())?;
    element(&mut out, MI_INT8, b"MCOS")?;
    element(&mut out, MI_INT8, class.as_bytes())?;
    element(&mut out, MI_MATRIX, data)?;
    Ok(out)
}

/// The payload of a 1x1 struct with the single field `MCOS`, holding `value`
fn mcos_struct(value: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    element(&mut out, MI_UINT32, &[2u32.to_le_bytes(), [0; 4]].concat())?;
    element(
        &mut out,
        MI_INT32,
        &[1i32.to_le_bytes(), 1i32.to_le_bytes()].concat(),
    )?;
    element(&mut out, MI_INT8, b"")?;
    element(&mut out, MI_INT32, &5i32.to_le_bytes())?;
    element(&mut out, MI_INT8, b"MCOS\0")?;
    element(&mut out, MI_MATRIX, value)?;
    Ok(out)
}

/// The subsystem data: a `uint8` array holding a MAT-file stream, as MATLAB writes it
fn subsystem(objs: &Builder) -> Result<Value> {
    let stream = |payload: &[u8]| -> Result<Vec<u8>> {
        let mut s = vec![0x00, 0x01, b'I', b'M', 0, 0, 0, 0];
        element(&mut s, MI_MATRIX, payload)?;
        Ok(s)
    };
    // the FileWrapper__ object holding the cells of every object
    let cells = objs.cells();
    let mut cell = Vec::new();
    element(&mut cell, MI_UINT32, &[1u32.to_le_bytes(), [0; 4]].concat())?;
    let dims = [(cells.len() as i32).to_le_bytes(), 1i32.to_le_bytes()].concat();
    element(&mut cell, MI_INT32, &dims)?;
    element(&mut cell, MI_INT8, b"")?;
    for (k, v) in cells.iter().enumerate() {
        let data = match v {
            // MATLAB writes the second cell as an empty miMATRIX element
            _ if k == 1 => Vec::new(),
            CellValue::Owned(v) => encode("", v, objs, true)?,
            CellValue::Borrowed(v) => encode("", v, objs, true)?,
            CellValue::Columns(columns) => {
                let mut c = Vec::new();
                element(&mut c, MI_UINT32, &[1u32.to_le_bytes(), [0; 4]].concat())?;
                let dims = [1i32.to_le_bytes(), (columns.len() as i32).to_le_bytes()].concat();
                element(&mut c, MI_INT32, &dims)?;
                element(&mut c, MI_INT8, b"")?;
                for v in columns.iter() {
                    element(&mut c, MI_MATRIX, &encode("", v, objs, true)?)?;
                }
                c
            }
        };
        element(&mut cell, MI_MATRIX, &data)?;
    }
    let wrapper = opaque("", "FileWrapper__", &cell)?;
    let mut data = stream(&mcos_struct(&wrapper)?)?;
    // followed by a uint8 array holding a stream of the same struct, without objects
    let empty = stream(&mcos_struct(&[])?)?;
    let empty = Value::Numeric(Numeric {
        dims: vec![1, empty.len()],
        real: Data::UInt8(empty),
        imag: None,
        logical: false,
    });
    element(&mut data, MI_MATRIX, &matrix("", &empty, objs)?)?;
    Ok(Value::Numeric(Numeric {
        dims: vec![1, data.len()],
        real: Data::UInt8(data),
        imag: None,
        logical: false,
    }))
}

/// Encodes a top-level element: a variable, or the unnamed subsystem data
fn top_level(
    name: &str,
    value: &Value,
    objs: &Builder,
    compression: Compression,
) -> Result<Vec<u8>> {
    let mut el = Vec::new();
    element(&mut el, MI_MATRIX, &matrix(name, value, objs)?)?;
    Ok(match compression {
        Compression::None => el,
        Compression::Zlib => {
            let mut enc = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(&el)?;
            let z = enc.finish()?;
            // compressed elements are not padded
            let mut out = Vec::with_capacity(z.len() + 8);
            out.extend(MI_COMPRESSED.to_le_bytes());
            out.extend(len32(z.len())?.to_le_bytes());
            out.extend(z);
            out
        }
    })
}

/// Encodes the top-level element of the variable `name`, which must not hold strings
///
/// String arrays are objects that live in the subsystem written at the end of the file,
/// so they are only written by [write_file].
pub(crate) fn variable(name: &str, value: &Value, compression: Compression) -> Result<Vec<u8>> {
    check_name(name)?;
    let objs = Builder::new([value]);
    if !objs.is_empty() {
        return Err(Error::Unsupported(
            "appending string arrays: write them with pure::MatFile".into(),
        ));
    }
    top_level(name, value, &objs, compression)
}

/// Writes a Level-5 MAT-file
pub(crate) fn write_file<W: Write>(
    w: &mut W,
    vars: &[(String, Value)],
    compression: Compression,
) -> Result<()> {
    let objs = Builder::new(vars.iter().map(|(_, v)| v));
    if objs.is_empty() {
        w.write_all(&header())?;
        for (name, value) in vars {
            check_name(name)?;
            w.write_all(&top_level(name, value, &objs, compression)?)?;
        }
        return Ok(());
    }
    // the header points to the subsystem, after the variables
    let mut body = Vec::new();
    for (name, value) in vars {
        check_name(name)?;
        body.extend(top_level(name, value, &objs, compression)?);
    }
    let mut h = header();
    h[116..124].copy_from_slice(&((HEADER_LEN + body.len()) as u64).to_le_bytes());
    w.write_all(&h)?;
    w.write_all(&body)?;
    w.write_all(&top_level("", &subsystem(&objs)?, &objs, compression)?)?;
    Ok(())
}
