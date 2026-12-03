//! Level-5 MAT-file binary parser
//!
//! Reference: MathWorks, "MAT-File Format", Level 5 MAT-files.

use super::mcos::{CellSource, Objects};
use super::value::{Cell, Char, Class, Data, Numeric, Sparse, Struct, Value};
use super::{Error, Result};
use flate2::read::ZlibDecoder;
use std::io::Read;

const HEADER_LEN: usize = 128;

// MAT-file data types
pub(super) const MI_INT8: u32 = 1;
pub(super) const MI_UINT8: u32 = 2;
pub(super) const MI_INT16: u32 = 3;
pub(super) const MI_UINT16: u32 = 4;
pub(super) const MI_INT32: u32 = 5;
pub(super) const MI_UINT32: u32 = 6;
pub(super) const MI_SINGLE: u32 = 7;
pub(super) const MI_DOUBLE: u32 = 9;
pub(super) const MI_INT64: u32 = 12;
pub(super) const MI_UINT64: u32 = 13;
pub(super) const MI_MATRIX: u32 = 14;
pub(super) const MI_COMPRESSED: u32 = 15;
pub(super) const MI_UTF8: u32 = 16;
pub(super) const MI_UTF16: u32 = 17;
pub(super) const MI_UTF32: u32 = 18;

// array flags
pub(super) const FLAG_COMPLEX: u32 = 0x0800;
pub(super) const FLAG_LOGICAL: u32 = 0x0200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endian {
    Little,
    Big,
}

fn malformed<S: Into<String>>(msg: S) -> Error {
    Error::Malformed(msg.into())
}

/// Byte cursor over a buffer of data elements
struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
    endian: Endian,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8], endian: Endian) -> Self {
        Self {
            buf,
            pos: 0,
            endian,
        }
    }
    fn is_empty(&self) -> bool {
        self.pos >= self.buf.len()
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&end| end <= self.buf.len())
            .ok_or_else(|| {
                malformed(format!(
                    "unexpected end of data: needed {n} bytes at offset {}, {} available",
                    self.pos,
                    self.buf.len().saturating_sub(self.pos)
                ))
            })?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(match self.endian {
            Endian::Little => u32::from_le_bytes(b),
            Endian::Big => u32::from_be_bytes(b),
        })
    }
    /// Reads the next data element, returning its type and payload
    ///
    /// Handles the small data element format and skips the 8-byte padding
    fn element(&mut self) -> Result<(u32, &'a [u8])> {
        let word = self.u32()?;
        if word >> 16 != 0 {
            // small data element: [nbytes:u16 | type:u16] + 4 bytes of data
            let (mi, n) = (word & 0xffff, (word >> 16) as usize);
            if n > 4 {
                return Err(malformed(format!("small data element of {n} bytes")));
            }
            let data = self.take(4)?;
            Ok((mi, &data[..n]))
        } else {
            let n = self.u32()? as usize;
            let data = self.take(n)?;
            if word != MI_COMPRESSED {
                // compressed elements are not padded; tolerate missing trailing padding
                let pad = (8 - n % 8) % 8;
                self.pos = (self.pos + pad).min(self.buf.len());
            }
            Ok((word, data))
        }
    }
}

/// Reads fixed-size primitives from a byte slice
macro_rules! prims {
    ($data:expr, $endian:expr, $prim:ty) => {{
        const N: usize = std::mem::size_of::<$prim>();
        $data.chunks_exact(N).map(move |c| {
            let a: [u8; N] = c.try_into().unwrap();
            match $endian {
                Endian::Little => <$prim>::from_le_bytes(a),
                Endian::Big => <$prim>::from_be_bytes(a),
            }
        })
    }};
}

/// Decodes the payload of storage type `mi` into a `Vec<$t>`
///
/// MATLAB may store data in a smaller type than the array class (e.g. a double
/// array holding small integers stored as `miUINT8`), so values are cast.
macro_rules! decode_as {
    ($t:ty, $mi:expr, $data:expr, $endian:expr) => {{
        let (mi, data, e) = ($mi, $data, $endian);
        let size = match mi {
            MI_INT8 | MI_UINT8 => 1,
            MI_INT16 | MI_UINT16 => 2,
            MI_INT32 | MI_UINT32 | MI_SINGLE => 4,
            MI_DOUBLE | MI_INT64 | MI_UINT64 => 8,
            _ => return Err(malformed(format!("invalid numeric data type {mi}"))),
        };
        if data.len() % size != 0 {
            return Err(malformed(format!(
                "{} bytes is not a multiple of the element size {size}",
                data.len()
            )));
        }
        let v: Vec<$t> = match mi {
            MI_INT8 => prims!(data, e, i8).map(|x| x as $t).collect(),
            MI_UINT8 => prims!(data, e, u8).map(|x| x as $t).collect(),
            MI_INT16 => prims!(data, e, i16).map(|x| x as $t).collect(),
            MI_UINT16 => prims!(data, e, u16).map(|x| x as $t).collect(),
            MI_INT32 => prims!(data, e, i32).map(|x| x as $t).collect(),
            MI_UINT32 => prims!(data, e, u32).map(|x| x as $t).collect(),
            MI_SINGLE => prims!(data, e, f32).map(|x| x as $t).collect(),
            MI_DOUBLE => prims!(data, e, f64).map(|x| x as $t).collect(),
            MI_INT64 => prims!(data, e, i64).map(|x| x as $t).collect(),
            MI_UINT64 => prims!(data, e, u64).map(|x| x as $t).collect(),
            _ => unreachable!(),
        };
        v
    }};
}

pub(super) fn decode_numeric(class: Class, mi: u32, data: &[u8], e: Endian) -> Result<Data> {
    Ok(match class {
        Class::Double => Data::Double(decode_as!(f64, mi, data, e)),
        Class::Single => Data::Single(decode_as!(f32, mi, data, e)),
        Class::Int8 => Data::Int8(decode_as!(i8, mi, data, e)),
        Class::UInt8 => Data::UInt8(decode_as!(u8, mi, data, e)),
        Class::Int16 => Data::Int16(decode_as!(i16, mi, data, e)),
        Class::UInt16 => Data::UInt16(decode_as!(u16, mi, data, e)),
        Class::Int32 => Data::Int32(decode_as!(i32, mi, data, e)),
        Class::UInt32 => Data::UInt32(decode_as!(u32, mi, data, e)),
        Class::Int64 => Data::Int64(decode_as!(i64, mi, data, e)),
        Class::UInt64 => Data::UInt64(decode_as!(u64, mi, data, e)),
        _ => unreachable!("{class} is not a numeric class"),
    })
}

pub(super) fn decode_chars(mi: u32, data: &[u8], e: Endian) -> Result<Vec<char>> {
    match mi {
        MI_UINT16 | MI_UTF16 => char::decode_utf16(prims!(data, e, u16))
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Char),
        MI_UTF8 => Ok(std::str::from_utf8(data)
            .map_err(|_| Error::Char)?
            .chars()
            .collect()),
        // UTF-8 if valid, Latin-1 otherwise
        MI_UINT8 | MI_INT8 => Ok(match std::str::from_utf8(data) {
            Ok(s) => s.chars().collect(),
            Err(_) => data.iter().map(|&b| b as char).collect(),
        }),
        MI_UINT32 | MI_UTF32 => prims!(data, e, u32)
            .map(|u| char::from_u32(u).ok_or(Error::Char))
            .collect(),
        _ => Err(malformed(format!("invalid character data type {mi}"))),
    }
}

fn expect_type(found: u32, expected: u32, what: &str) -> Result<()> {
    if found == expected {
        Ok(())
    } else {
        Err(malformed(format!(
            "{what}: expected data type {expected}, found {found}"
        )))
    }
}

/// Parses the payload of a `miMATRIX` element into its name and value
fn parse_matrix(data: &[u8], e: Endian, objs: &Objects) -> Result<(String, Value)> {
    if data.is_empty() {
        // an empty miMATRIX element stands for an empty array
        return Ok((
            String::new(),
            Value::Numeric(Numeric {
                dims: vec![0, 0],
                real: Data::Double(Vec::new()),
                imag: None,
                logical: false,
            }),
        ));
    }
    let mut c = Cursor::new(data, e);

    // array flags
    let (mi, flags) = c.element()?;
    expect_type(mi, MI_UINT32, "array flags")?;
    let flags = prims!(flags, e, u32)
        .next()
        .ok_or_else(|| malformed("empty array flags"))?;
    let class = Class::from_code((flags & 0xff) as u8);
    let complex = flags & FLAG_COMPLEX != 0;
    let logical = flags & FLAG_LOGICAL != 0;

    if class == Class::Opaque {
        return parse_opaque(&mut c, e, objs);
    }

    // dimensions
    let (mi, dims) = c.element()?;
    expect_type(mi, MI_INT32, "dimensions")?;
    let dims = prims!(dims, e, i32)
        .map(|d| usize::try_from(d).map_err(|_| malformed(format!("negative dimension {d}"))))
        .collect::<Result<Vec<usize>>>()?;
    let nel: usize = dims.iter().product();

    // name
    let (mi, name) = c.element()?;
    if mi != MI_INT8 && mi != MI_UINT8 && mi != MI_UTF8 {
        return Err(malformed(format!("array name: invalid data type {mi}")));
    }
    let name =
        String::from_utf8(name.to_vec()).map_err(|_| malformed("array name is not valid UTF-8"))?;

    let value = match class {
        Class::Double
        | Class::Single
        | Class::Int8
        | Class::UInt8
        | Class::Int16
        | Class::UInt16
        | Class::Int32
        | Class::UInt32
        | Class::Int64
        | Class::UInt64 => {
            let (mi, re) = c.element()?;
            let real = decode_numeric(class, mi, re, e)?;
            let imag = if complex {
                let (mi, im) = c.element()?;
                Some(decode_numeric(class, mi, im, e)?)
            } else {
                None
            };
            if real.len() != nel || imag.as_ref().is_some_and(|im| im.len() != nel) {
                return Err(malformed(format!(
                    "{name}: {} elements for dimensions {dims:?}",
                    real.len()
                )));
            }
            Value::Numeric(Numeric {
                dims,
                real,
                imag,
                logical,
            })
        }
        Class::Char => {
            let chars = if c.is_empty() {
                Vec::new()
            } else {
                let (mi, d) = c.element()?;
                decode_chars(mi, d, e)?
            };
            Value::Char(Char { dims, chars })
        }
        Class::Cell => {
            let cells = (0..nel)
                .map(|_| {
                    let (mi, d) = c.element()?;
                    expect_type(mi, MI_MATRIX, "cell element")?;
                    parse_matrix(d, e, objs).map(|(_, v)| v)
                })
                .collect::<Result<Vec<_>>>()?;
            Value::Cell(Cell { dims, cells })
        }
        Class::Struct => {
            let (mi, len) = c.element()?;
            expect_type(mi, MI_INT32, "field name length")?;
            let len = prims!(len, e, i32)
                .next()
                .and_then(|l| usize::try_from(l).ok())
                .filter(|&l| l > 0)
                .ok_or_else(|| malformed("invalid field name length"))?;
            let (mi, names) = c.element()?;
            if mi != MI_INT8 && mi != MI_UINT8 {
                return Err(malformed(format!("field names: invalid data type {mi}")));
            }
            let fields = names
                .chunks(len)
                .map(|n| {
                    let n = n.split(|&b| b == 0).next().unwrap_or_default();
                    String::from_utf8(n.to_vec())
                        .map_err(|_| malformed("field name is not valid UTF-8"))
                })
                .collect::<Result<Vec<_>>>()?;
            let values = (0..nel * fields.len())
                .map(|_| {
                    let (mi, d) = c.element()?;
                    expect_type(mi, MI_MATRIX, "struct field")?;
                    parse_matrix(d, e, objs).map(|(_, v)| v)
                })
                .collect::<Result<Vec<_>>>()?;
            Value::Struct(Struct {
                dims,
                fields,
                values,
            })
        }
        Class::Sparse => {
            let &[nrows, ncols] = dims.as_slice() else {
                return Err(malformed(format!(
                    "{name}: sparse array of rank {}",
                    dims.len()
                )));
            };
            let mut indices = |what: &str| -> Result<Vec<usize>> {
                let (mi, d) = c.element()?;
                decode_as!(i64, mi, d, e)
                    .into_iter()
                    .map(|i| {
                        usize::try_from(i)
                            .map_err(|_| malformed(format!("{name}: negative sparse {what} {i}")))
                    })
                    .collect()
            };
            // row indices, then column pointers
            let mut row_indices = indices("row index")?;
            let col_ptrs = indices("column pointer")?;
            let nnz = col_ptrs.get(ncols).copied().unwrap_or(0);
            let (mi, d) = c.element()?;
            let mut real = decode_as!(f64, mi, d, e);
            let mut imag = if complex {
                let (mi, d) = c.element()?;
                Some(decode_as!(f64, mi, d, e))
            } else {
                None
            };
            // the stored arrays hold nzmax >= nnz entries
            row_indices.truncate(nnz);
            real.truncate(nnz);
            if let Some(imag) = imag.as_mut() {
                imag.truncate(nnz);
                if imag.len() != nnz {
                    return Err(malformed(format!(
                        "{name}: sparse imaginary part too short"
                    )));
                }
            }
            let mut sparse = Sparse::from_csc(nrows, ncols, col_ptrs, row_indices, real)
                .map_err(|err| malformed(format!("{name}: {err}")))?;
            sparse.imag = imag;
            sparse.logical = logical;
            Value::Sparse(sparse)
        }
        class => Value::Unsupported { class, dims },
    };
    Ok((name, value))
}

/// An object: name, type system (`MCOS` for MATLAB classes), class name, then its data
fn parse_opaque(c: &mut Cursor, e: Endian, objs: &Objects) -> Result<(String, Value)> {
    let mut text = |what: &str| -> Result<String> {
        let (mi, t) = c.element()?;
        if mi != MI_INT8 && mi != MI_UINT8 && mi != MI_UTF8 {
            return Err(malformed(format!("object {what}: invalid data type {mi}")));
        }
        String::from_utf8(t.to_vec()).map_err(|_| malformed(format!("object {what} is not UTF-8")))
    };
    let name = text("name")?;
    let system = text("type system")?;
    let class = text("class name")?;
    let (mi, d) = c.element()?;
    expect_type(mi, MI_MATRIX, "object data")?;
    let (_, data) = parse_matrix(d, e, objs)?;
    let value = match (system.as_str(), class.as_str()) {
        ("MCOS", class) => objs.resolve(class, &data)?,
        _ => Value::Unsupported {
            class: Class::Opaque,
            dims: vec![1, 1],
        },
    };
    Ok((name, value))
}

/// The MAT-file stream of the subsystem, whose element starts at `offset`
///
/// The subsystem data is a `uint8` array holding a MAT-file stream: version and endian
/// indicator, then elements.
fn subsystem_stream(bytes: &[u8], offset: usize, e: Endian) -> Result<(Vec<u8>, Endian)> {
    let mut c = Cursor::new(bytes.get(offset..).unwrap_or_default(), e);
    let (mi, data) = c.element()?;
    let (_, value) = match mi {
        MI_MATRIX => parse_matrix(data, e, &Objects::default())?,
        MI_COMPRESSED => {
            let mut buf = Vec::new();
            ZlibDecoder::new(data)
                .read_to_end(&mut buf)
                .map_err(|e| malformed(format!("zlib decompression failed: {e}")))?;
            let (_, data) = Cursor::new(&buf, e).element()?;
            parse_matrix(data, e, &Objects::default())?
        }
        _ => return Err(malformed("subsystem data is not an array")),
    };
    let Value::Numeric(Numeric {
        real: Data::UInt8(stream),
        ..
    }) = value
    else {
        return Err(malformed("subsystem data is not a uint8 array"));
    };
    let se = match stream.get(2..4) {
        Some(b"IM") => Endian::Little,
        Some(b"MI") => Endian::Big,
        _ => return Err(malformed("subsystem data without an endian indicator")),
    };
    Ok((stream, se))
}

/// The cells of the subsystem's `FileWrapper__` object, parsed on demand
struct Cells<'a> {
    cells: Vec<&'a [u8]>,
    endian: Endian,
}

impl<'a> Cells<'a> {
    /// Finds the cells in the subsystem stream: its first element is a 1x1 struct whose
    /// field `MCOS` is the `FileWrapper__` object, whose data is the cell array
    fn new(stream: &'a [u8], e: Endian) -> Result<Self> {
        let next = |c: &mut Cursor<'a>, n: usize| -> Result<&'a [u8]> {
            for _ in 0..n {
                c.element()?;
            }
            let (mi, d) = c.element()?;
            expect_type(mi, MI_MATRIX, "subsystem array")?;
            Ok(d)
        };
        let mut c = Cursor::new(stream.get(8..).unwrap_or_default(), e);
        let s = next(&mut c, 0)?;
        // struct: flags, dims, name, field name length, field names, then the field
        let o = next(&mut Cursor::new(s, e), 5)?;
        // object: flags, name, type system, class name, then its data
        let cell = next(&mut Cursor::new(o, e), 4)?;
        // cell: flags, dims, name, then the cells
        let mut c = Cursor::new(cell, e);
        for _ in 0..3 {
            c.element()?;
        }
        let mut cells = Vec::new();
        while !c.is_empty() {
            let (mi, d) = c.element()?;
            expect_type(mi, MI_MATRIX, "subsystem cell")?;
            cells.push(d);
        }
        Ok(Self { cells, endian: e })
    }
}

impl CellSource for Cells<'_> {
    fn len(&self) -> usize {
        self.cells.len()
    }
    fn cell(&self, index: usize, objs: &Objects) -> Result<Value> {
        let data = self
            .cells
            .get(index)
            .ok_or_else(|| malformed(format!("subsystem cell {index} not found")))?;
        Ok(parse_matrix(data, self.endian, objs)?.1)
    }
}

/// Parses a Level-5 MAT-file
pub(crate) fn parse_file(bytes: &[u8]) -> Result<(String, Vec<(String, Value)>)> {
    if bytes.len() < HEADER_LEN {
        return Err(Error::NotMat(
            "file is shorter than the 128-byte header".into(),
        ));
    }
    let endian = match &bytes[126..128] {
        b"IM" => Endian::Little,
        b"MI" => Endian::Big,
        _ => {
            return Err(Error::NotMat(
                "missing Level-5 endian indicator (Level-4 MAT-files are not supported)".into(),
            ));
        }
    };
    let version = prims!(&bytes[124..126], endian, u16).next().unwrap();
    match version {
        0x0100 => (),
        #[cfg(feature = "v73")]
        0x0200 => return super::v73::parse_file(bytes.to_vec()),
        #[cfg(not(feature = "v73"))]
        0x0200 => {
            return Err(Error::Unsupported(
                "v7.3 (HDF5-based) MAT-files need the `v73` feature".into(),
            ));
        }
        v => return Err(Error::Unsupported(format!("MAT-file version {v:#06x}"))),
    }
    let header = String::from_utf8_lossy(&bytes[..116])
        .trim_end_matches(['\0', ' '])
        .to_string();

    // the objects of the subsystem, before the variables that refer to them; a subsystem
    // that can't be decoded leaves the objects unsupported
    let offset = prims!(&bytes[116..124], endian, u64).next().unwrap();
    let stream = match usize::try_from(offset) {
        Ok(o) if o >= HEADER_LEN && o < bytes.len() => subsystem_stream(bytes, o, endian).ok(),
        _ => None,
    };
    let cells = stream.as_ref().and_then(|(s, se)| Cells::new(s, *se).ok());
    let objs = cells
        .as_ref()
        .and_then(|c| Objects::new(c).ok())
        .unwrap_or_default();

    let mut vars = Vec::new();
    let mut c = Cursor::new(&bytes[HEADER_LEN..], endian);
    while !c.is_empty() {
        let (mi, data) = c.element()?;
        let var = match mi {
            MI_MATRIX => parse_matrix(data, endian, &objs)?,
            MI_COMPRESSED => {
                let mut buf = Vec::new();
                ZlibDecoder::new(data)
                    .read_to_end(&mut buf)
                    .map_err(|e| malformed(format!("zlib decompression failed: {e}")))?;
                let mut inner = Cursor::new(&buf, endian);
                let (mi, data) = inner.element()?;
                if mi != MI_MATRIX {
                    continue;
                }
                parse_matrix(data, endian, &objs)?
            }
            // top-level elements other than arrays carry no variables
            _ => continue,
        };
        // unnamed top-level arrays hold MATLAB subsystem data
        if !var.0.is_empty() {
            vars.push(var);
        }
    }
    Ok((header, vars))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a Level-5 file by hand: header + one uncompressed `x = [1 2 3]` (int16)
    fn file(endian: Endian) -> Vec<u8> {
        let w32 = |v: u32| match endian {
            Endian::Little => v.to_le_bytes(),
            Endian::Big => v.to_be_bytes(),
        };
        let w16 = |v: u16| match endian {
            Endian::Little => v.to_le_bytes(),
            Endian::Big => v.to_be_bytes(),
        };
        let mut m = Vec::new();
        // flags
        m.extend(w32(MI_UINT32));
        m.extend(w32(8));
        m.extend(w32(10)); // mxINT16_CLASS
        m.extend(w32(0));
        // dims
        m.extend(w32(MI_INT32));
        m.extend(w32(8));
        m.extend(w32(1));
        m.extend(w32(3));
        // name "x" as a small element
        m.extend(w32((1 << 16) | MI_INT8));
        m.extend([b'x', 0, 0, 0]);
        // data stored as miUINT8 although class is int16
        m.extend(w32(MI_UINT8));
        m.extend(w32(3));
        m.extend([1, 2, 3, 0, 0, 0, 0, 0]);

        let mut f = vec![b' '; 116];
        f[..10].copy_from_slice(b"MATLAB 5.0");
        f.extend([0; 8]);
        f.extend(w16(0x0100));
        f.extend(w16(u16::from_be_bytes(*b"MI")));
        f.extend(w32(MI_MATRIX));
        f.extend(w32(m.len() as u32));
        f.extend(m);
        f
    }

    #[test]
    fn both_endians() {
        for e in [Endian::Little, Endian::Big] {
            let (_, vars) = parse_file(&file(e)).unwrap();
            assert_eq!(vars.len(), 1);
            let (name, value) = &vars[0];
            assert_eq!(name, "x");
            let Value::Numeric(n) = value else {
                panic!("not numeric")
            };
            assert_eq!(n.dims, [1, 3]);
            assert_eq!(n.real, Data::Int16(vec![1, 2, 3]));
        }
    }

    #[test]
    fn rejects_fake_v73() {
        let mut f = file(Endian::Little);
        f[124..126].copy_from_slice(&0x0200u16.to_le_bytes());
        // without the v73 feature, or not an HDF5 file
        assert!(parse_file(&f).is_err());
    }

    #[test]
    fn truncated() {
        let f = file(Endian::Little);
        assert!(matches!(
            parse_file(&f[..f.len() - 12]),
            Err(Error::Malformed(_))
        ));
    }
}
