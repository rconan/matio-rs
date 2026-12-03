//! MATLAB class objects (MCOS): decoding and encoding of `string` arrays
//!
//! A MATLAB object is stored as a reference, a `uint32` array
//! `[0xDD000000, ndims, dims..., object ids..., class id]`, into the file's subsystem. The
//! subsystem holds a `FileWrapper__` object: a cell array whose first cell is a metadata
//! blob and whose next cells are the property values of every object.
//!
//! The metadata blob starts with a version, the number of names and 8 offsets, followed by
//! the NUL-terminated names (padded to 8 bytes) and these regions:
//! 1. classes: `[package name, class name, 0, 0]` (1-based name indices), from class id 0
//! 2. properties of objects saved by `saveobj`, from id 0: `[n, (name, type, value) x n]`
//!    padded to an even number of words; type 1 points to cell `value + 2`
//! 3. objects, from id 0: `[class id, 0, 0, saveobj id, normal object id, dependency id]`
//! 4. properties of the other objects, laid out like region 2
//! 5. to 7. dynamic properties and other data, unused here
//!
//! A `string` array is one object, whatever its size, with a single property `any`: a
//! `uint64` array `[1, ndims, dims..., length of each string (u64::MAX: <missing>),
//! UTF-16 code units packed 4 per word]`.

use super::value::{Cell, Class, Data, Numeric, StringArray, Struct, Value};
use super::{Error, Result};
use std::collections::HashMap;

/// First word of an object reference
pub(crate) const MAGIC: u32 = 0xDD00_0000;
/// Version of the metadata blob written
const VERSION: u32 = 4;
const MISSING: u64 = u64::MAX;

fn malformed(msg: impl Into<String>) -> Error {
    Error::Malformed(format!("MATLAB object data: {}", msg.into()))
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&w| u32::from_le_bytes(w))
        .collect()
}

/// Property lists (regions 2 and 4): `(name index, type, value)` per property
fn properties(words: &[u32]) -> Result<Vec<Vec<(u32, u32, u32)>>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let n = words[i] as usize;
        let props = words
            .get(i + 1..i + 1 + 3 * n)
            .ok_or_else(|| malformed("truncated property list"))?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[n, t, v]| (n, t, v))
            .collect();
        out.push(props);
        i += 1 + 3 * n;
        i += i % 2; // padded to 8 bytes
    }
    Ok(out)
}

/// Decodes the `uint64` data of a string array
fn decode_string(payload: &[u64]) -> Result<StringArray> {
    let [1, ndims, rest @ ..] = payload else {
        return Err(malformed("unknown string data version"));
    };
    let ndims = *ndims as usize;
    let dims: Vec<usize> = rest
        .get(..ndims)
        .ok_or_else(|| malformed("truncated string dimensions"))?
        .iter()
        .map(|&d| d as usize)
        .collect();
    let nel: usize = dims.iter().product();
    let lens = rest
        .get(ndims..ndims + nel)
        .ok_or_else(|| malformed("truncated string lengths"))?;
    let units: Vec<u16> = rest[ndims + nel..]
        .iter()
        .flat_map(|w| (0..4).map(move |k| (w >> (16 * k)) as u16))
        .collect();
    let mut at = 0;
    let mut strings = Vec::with_capacity(nel);
    for &len in lens {
        if len == MISSING {
            strings.push(None);
            continue;
        }
        let chunk = units
            .get(at..at + len as usize)
            .ok_or_else(|| malformed("truncated string characters"))?;
        strings.push(Some(String::from_utf16(chunk).map_err(|_| Error::Char)?));
        at += len as usize;
    }
    StringArray::new(dims, strings)
}

fn encode_string(s: &StringArray) -> Vec<u64> {
    let mut out = vec![1, s.dims.len() as u64];
    out.extend(s.dims.iter().map(|&d| d as u64));
    let mut units: Vec<u16> = Vec::new();
    for s in &s.strings {
        match s {
            Some(s) => {
                let before = units.len();
                units.extend(s.encode_utf16());
                out.push((units.len() - before) as u64);
            }
            None => out.push(MISSING),
        }
    }
    units.resize(units.len().next_multiple_of(4), 0);
    out.extend(units.as_chunks::<4>().0.iter().map(|u| {
        u.iter()
            .enumerate()
            .fold(0u64, |w, (k, &c)| w | (c as u64) << (16 * k))
    }));
    out
}

/// The decoded objects of a file's subsystem
#[derive(Default)]
pub(crate) struct Objects {
    /// string arrays by object id, or why they could not be decoded
    strings: HashMap<u32, std::result::Result<StringArray, String>>,
}

impl Objects {
    /// Decodes the cells of a `FileWrapper__` object
    pub(crate) fn from_cells(cells: &[Value]) -> Result<Self> {
        let Some(Value::Numeric(Numeric {
            real: Data::UInt8(meta),
            ..
        })) = cells.first()
        else {
            return Err(malformed("missing metadata"));
        };
        if meta.len() < 40 {
            return Err(malformed("metadata too short"));
        }
        let head = words(&meta[..40]);
        let nnames = head[1] as usize;
        let mut offsets: Vec<usize> = head[2..10].iter().map(|&o| o as usize).collect();
        if offsets.windows(2).any(|w| w[0] > w[1]) || offsets[7] > meta.len() {
            return Err(malformed("invalid metadata offsets"));
        }
        offsets.insert(0, 40);
        let names: Vec<String> = meta[40..offsets[1]]
            .split(|&b| b == 0)
            .take(nnames)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .collect();
        let name = |i: u32| (i as usize).checked_sub(1).and_then(|i| names.get(i));
        let region = |k: usize| words(&meta[offsets[k]..offsets[k + 1]]);

        let classes: Vec<Option<&String>> = region(1)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| name(c[1]))
            .collect();
        let saveobj = properties(&region(2))?;
        let objects: Vec<[u32; 6]> = region(3).as_chunks::<6>().0.to_vec();
        let normal = properties(&region(4))?;

        let mut strings = HashMap::new();
        for (id, &[class, _, _, save_id, norm_id, _]) in objects.iter().enumerate().skip(1) {
            if classes
                .get(class as usize)
                .copied()
                .flatten()
                .map(String::as_str)
                != Some("string")
            {
                continue;
            }
            let props = if save_id > 0 {
                saveobj.get(save_id as usize)
            } else {
                normal.get(norm_id as usize)
            };
            let payload = props
                .into_iter()
                .flatten()
                .find(|&&(n, t, _)| t == 1 && name(n).is_some_and(|n| n == "any"))
                .and_then(|&(_, _, v)| cells.get(v as usize + 2));
            let decoded = match payload {
                Some(Value::Numeric(Numeric {
                    real: Data::UInt64(words),
                    ..
                })) => decode_string(words).map_err(|e| e.to_string()),
                _ => Err("string data not found".to_string()),
            };
            strings.insert(id as u32, decoded);
        }
        Ok(Self { strings })
    }

    /// Resolves the object reference `reference` of class `class`
    pub(crate) fn resolve(&self, class: &str, reference: &Value) -> Result<Value> {
        let unsupported = |dims: Vec<usize>| Value::Unsupported {
            class: Class::Object,
            dims,
        };
        let Some(Numeric {
            real: Data::UInt32(r),
            ..
        }) = reference.as_numeric()
        else {
            return Ok(unsupported(vec![1, 1]));
        };
        let [MAGIC, ndims, rest @ ..] = r.as_slice() else {
            return Ok(unsupported(vec![1, 1]));
        };
        let dims: Vec<usize> = rest
            .iter()
            .take(*ndims as usize)
            .map(|&d| d as usize)
            .collect();
        let ids = &rest[dims.len().min(rest.len())..];
        match (class, ids) {
            ("string", [id, _class_id]) if dims.iter().product::<usize>() == 1 => {
                match self.strings.get(id) {
                    Some(Ok(s)) => Ok(Value::String(s.clone())),
                    Some(Err(e)) => Err(malformed(e.clone())),
                    None => Err(malformed(format!("string object {id} not found"))),
                }
            }
            _ => Ok(unsupported(dims)),
        }
    }
}

/// The string arrays of the variables being written, and their object ids
#[derive(Default)]
pub(crate) struct Builder {
    ids: HashMap<*const StringArray, u32>,
    payloads: Vec<Vec<u64>>,
}

impl Builder {
    /// Collects the string arrays of the variables, in order
    pub(crate) fn new<'v>(values: impl IntoIterator<Item = &'v Value>) -> Self {
        let mut b = Self::default();
        for v in values {
            b.collect(v);
        }
        b
    }
    fn collect(&mut self, value: &Value) {
        match value {
            Value::String(s) => {
                let id = self.payloads.len() as u32 + 1;
                self.ids.insert(s as *const _, id);
                self.payloads.push(encode_string(s));
            }
            Value::Cell(c) => c.cells.iter().for_each(|v| self.collect(v)),
            Value::Struct(s) => s.values.iter().for_each(|v| self.collect(v)),
            _ => (),
        }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.payloads.is_empty()
    }
    /// The object reference of a collected string array, a 6x1 `uint32` array
    pub(crate) fn reference(&self, s: &StringArray) -> Value {
        let id = self.ids[&(s as *const _)];
        Value::Numeric(Numeric {
            dims: vec![6, 1],
            real: Data::UInt32(vec![MAGIC, 2, 1, 1, id, 1]),
            imag: None,
            logical: false,
        })
    }
    /// The metadata blob for the collected string arrays (all of class `string`)
    fn metadata(&self) -> Vec<u8> {
        let n = self.payloads.len() as u32;
        let mut names = b"any\0string\0".to_vec();
        names.resize(names.len().next_multiple_of(8), 0);
        let mut regions: Vec<Vec<u32>> = vec![
            // classes: `string` is class 1
            vec![0, 0, 0, 0, 0, 2, 0, 0],
            // saveobj properties: object k has `any` = cell k + 2
            [0, 0]
                .into_iter()
                .chain((0..n).flat_map(|k| [1, 1, 1, k]))
                .collect(),
            // objects
            [0; 6]
                .into_iter()
                .chain((1..=n).flat_map(|id| [1, 0, 0, id, 0, id]))
                .collect(),
            vec![0, 0],
            vec![],
            vec![],
            vec![0, 0],
        ];
        let mut offsets = Vec::with_capacity(8);
        let mut at = 40 + names.len();
        for r in &regions {
            offsets.push(at as u32);
            at += 4 * r.len();
        }
        // the start of each region, then the end of the last one
        offsets.push(at as u32);
        let mut out: Vec<u8> = [VERSION, 2]
            .into_iter()
            .chain(offsets)
            .flat_map(u32::to_le_bytes)
            .collect();
        out.extend(names);
        for r in regions.drain(..) {
            out.extend(r.into_iter().flat_map(u32::to_le_bytes));
        }
        out
    }
    /// The cells of the `FileWrapper__` object, as MATLAB writes them
    pub(crate) fn cells(&self) -> Vec<Value> {
        let numeric = |dims: Vec<usize>, real: Data| {
            Value::Numeric(Numeric {
                dims,
                real,
                imag: None,
                logical: false,
            })
        };
        let meta = self.metadata();
        // per class, including the class 0 placeholder
        let templates = || {
            Value::Cell(Cell {
                dims: vec![2, 1],
                cells: vec![
                    Value::Struct(Struct {
                        dims: vec![1, 0],
                        fields: vec![],
                        values: vec![],
                    });
                    2
                ],
            })
        };
        let mut cells = vec![
            numeric(vec![meta.len(), 1], Data::UInt8(meta)),
            numeric(vec![0, 0], Data::Double(vec![])),
        ];
        cells.extend(
            self.payloads
                .iter()
                .map(|p| numeric(vec![1, p.len()], Data::UInt64(p.clone()))),
        );
        cells.push(templates());
        cells.push(numeric(vec![2, 1], Data::Int32(vec![0, 0])));
        cells.push(templates());
        cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_payload_round_trip() {
        let s = StringArray::new(
            vec![2, 2],
            vec![
                Some("a".into()),
                None,
                Some("".into()),
                Some("héllo 🦀!".into()),
            ],
        )
        .unwrap();
        let p = encode_string(&s);
        assert_eq!(p[..8], [1, 2, 2, 2, 1, MISSING, 0, 9]);
        assert_eq!(decode_string(&p).unwrap(), s);
    }

    /// The metadata written for MATLAB's own 10 strings is byte for byte MATLAB's
    #[test]
    fn metadata_layout() {
        let strings: Vec<Value> = (0..10).map(|_| StringArray::scalar("x").into()).collect();
        let meta = Builder::new(&strings).metadata();
        assert_eq!(meta.len(), 536);
        let w = words(&meta);
        assert_eq!(w[..10], [4, 2, 56, 88, 256, 520, 528, 528, 528, 536]);
        let cells = Builder::new(&strings).cells();
        assert_eq!(cells.len(), 15);
        let objs = Objects::from_cells(&cells).unwrap();
        assert_eq!(objs.strings.len(), 10);
    }
}
