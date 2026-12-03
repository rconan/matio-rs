//! MAT-file v7.3: HDF5 files with MATLAB conventions (`v73` feature)
//!
//! A v7.3 file is an HDF5 file behind a 512-byte userblock that starts with the usual
//! 128-byte MAT-file header (version 0x0200). Each variable is an HDF5 object of the root
//! group carrying a `MATLAB_class` attribute:
//!
//! | MATLAB | HDF5 |
//! |---|---|
//! | numeric, logical | dataset of the class type (`uint8` with `MATLAB_int_decode` 1 for logical) |
//! | complex | dataset of a `{real, imag}` compound |
//! | char | `uint16` dataset of UTF-16 code units, `MATLAB_int_decode` 2 |
//! | cell | dataset of object references to the elements, stored in `/#refs#` |
//! | 1x1 struct | group of the fields, listed in order by a `MATLAB_fields` attribute |
//! | struct array | group of one object-reference dataset per field (no `MATLAB_class`) |
//! | sparse | group with a `MATLAB_sparse` attribute (the number of rows) and `data`, `ir`, `jc` datasets |
//! | empty array | `uint64` dataset of the MATLAB dimensions, with a `MATLAB_empty` attribute |
//!
//! HDF5 dimensions are the MATLAB dimensions reversed, so the data keeps MATLAB's
//! column-major order.

use super::mcos::{Builder, CellSource, CellValue, Objects};
use super::parse::{
    Endian, MI_DOUBLE, MI_INT8, MI_INT16, MI_INT32, MI_INT64, MI_SINGLE, MI_UINT8, MI_UINT16,
    MI_UINT32, MI_UINT64, decode_numeric,
};
use super::value::{Cell, Char, Class, Data, Numeric, Sparse, Struct, Value};
use super::write::{char_units, data_bytes, header_for};
use super::{Error, Result, check_name};
use hdf5_pure::{
    AttrValue, CompoundTypeBuilder, DType, Dataset, DatasetBuilder, Datatype, File, FileBuilder,
    FinishedGroup, Group, GroupBuilder, LibVer, Object, UserblockSize,
};
use std::collections::{HashMap, VecDeque};
use std::io::Write;

/// The group holding the elements of cells and struct arrays
const REFS: &str = "#refs#";
/// The group holding the `MCOS` references to the data of MATLAB objects
const SUBSYSTEM: &str = "#subsystem#";

fn h5(e: impl std::fmt::Display) -> Error {
    Error::Hdf5(e.to_string())
}

fn malformed(msg: impl Into<String>) -> Error {
    Error::Malformed(msg.into())
}

/// The class name of `MATLAB_class` for a numeric class
fn class_name(class: Class) -> Option<&'static str> {
    Some(match class {
        Class::Double => "double",
        Class::Single => "single",
        Class::Int8 => "int8",
        Class::UInt8 => "uint8",
        Class::Int16 => "int16",
        Class::UInt16 => "uint16",
        Class::Int32 => "int32",
        Class::UInt32 => "uint32",
        Class::Int64 => "int64",
        Class::UInt64 => "uint64",
        _ => return None,
    })
}

fn numeric_class(name: &str) -> Option<Class> {
    Some(match name {
        "double" => Class::Double,
        "single" => Class::Single,
        "int8" => Class::Int8,
        "uint8" => Class::UInt8,
        "int16" => Class::Int16,
        "uint16" => Class::UInt16,
        "int32" => Class::Int32,
        "uint32" => Class::UInt32,
        "int64" => Class::Int64,
        "uint64" => Class::UInt64,
        _ => return None,
    })
}

// ------------------------------------------------------------------------------------------
// Reading
// ------------------------------------------------------------------------------------------

struct Attrs(HashMap<String, AttrValue>);

impl Attrs {
    fn class(&self) -> Option<&str> {
        match self.0.get("MATLAB_class")? {
            AttrValue::AsciiString(s) | AttrValue::String(s) => Some(s),
            _ => None,
        }
    }
    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
    fn uint(&self, name: &str) -> Option<u64> {
        match self.0.get(name)? {
            AttrValue::U64(x) => Some(*x),
            AttrValue::U32(x) => Some(*x as u64),
            AttrValue::U16(x) => Some(*x as u64),
            AttrValue::U8(x) => Some(*x as u64),
            AttrValue::I64(x) => u64::try_from(*x).ok(),
            AttrValue::I32(x) => u64::try_from(*x).ok(),
            _ => None,
        }
    }
    fn fields(&self) -> Option<Vec<String>> {
        match self.0.get("MATLAB_fields")? {
            AttrValue::VarLenAsciiCharArray(f) | AttrValue::StringArray(f) => Some(f.clone()),
            _ => None,
        }
    }
}

/// The `MI_*` storage type of a primitive HDF5 type
fn mi_type(dtype: &DType) -> Result<u32> {
    Ok(match dtype {
        DType::F64 => MI_DOUBLE,
        DType::F32 => MI_SINGLE,
        DType::I8 => MI_INT8,
        DType::U8 => MI_UINT8,
        DType::I16 => MI_INT16,
        DType::U16 => MI_UINT16,
        DType::I32 => MI_INT32,
        DType::U32 => MI_UINT32,
        DType::I64 => MI_INT64,
        DType::U64 => MI_UINT64,
        dt => return Err(Error::Unsupported(format!("HDF5 datatype {dt}"))),
    })
}

fn width(mi: u32) -> usize {
    match mi {
        MI_INT8 | MI_UINT8 => 1,
        MI_INT16 | MI_UINT16 => 2,
        MI_INT32 | MI_UINT32 | MI_SINGLE => 4,
        _ => 8,
    }
}

/// MATLAB dimensions from an HDF5 shape
fn matlab_dims(shape: &[u64]) -> Vec<usize> {
    let mut dims: Vec<usize> = shape.iter().rev().map(|&d| d as usize).collect();
    while dims.len() < 2 {
        dims.push(1);
    }
    dims
}

/// Reads a dataset of a primitive type into data of that type
///
/// The typed readers decode a window at a time: the dataset is never held twice.
fn read_data(ds: &Dataset, dtype: &DType) -> Result<Data> {
    Ok(match dtype {
        DType::F64 => Data::Double(ds.read_f64().map_err(h5)?),
        DType::F32 => Data::Single(ds.read_f32().map_err(h5)?),
        DType::I8 => Data::Int8(ds.read_i8().map_err(h5)?),
        DType::U8 => Data::UInt8(ds.read_u8().map_err(h5)?),
        DType::I16 => Data::Int16(ds.read_i16().map_err(h5)?),
        DType::U16 => Data::UInt16(ds.read_u16().map_err(h5)?),
        DType::I32 => Data::Int32(ds.read_i32().map_err(h5)?),
        DType::U32 => Data::UInt32(ds.read_u32().map_err(h5)?),
        DType::I64 => Data::Int64(ds.read_i64().map_err(h5)?),
        DType::U64 => Data::UInt64(ds.read_u64().map_err(h5)?),
        dt => return Err(Error::Unsupported(format!("HDF5 datatype {dt}"))),
    })
}

/// Converts data stored as another type to `class`
fn into_class(data: Data, class: Class) -> Result<Data> {
    if data.class() == class {
        return Ok(data);
    }
    let (mi, bytes) = data_bytes(&data);
    decode_numeric(class, mi, &bytes, Endian::Little)
}

fn read_class(ds: &Dataset, class: Class) -> Result<Data> {
    into_class(read_data(ds, &ds.dtype().map_err(h5)?)?, class)
}

fn usizes(ds: &Dataset) -> Result<Vec<usize>> {
    let Data::UInt64(v) = read_class(ds, Class::UInt64)? else {
        unreachable!()
    };
    Ok(v.into_iter().map(|x| x as usize).collect())
}

/// Complex data split into its storage type, real part and imaginary part
type ComplexParts = (u32, Vec<u8>, Vec<u8>);

/// Splits `{real, imag}` compound data into its two parts
fn split_complex(dtype: &DType, raw: &[u8]) -> Result<Option<ComplexParts>> {
    let DType::Compound(fields) = dtype else {
        return Ok(None);
    };
    let [(re, re_t), (im, im_t)] = fields.as_slice() else {
        return Err(Error::Unsupported(format!(
            "HDF5 compound datatype {dtype}"
        )));
    };
    if re != "real" || im != "imag" || re_t != im_t {
        return Err(Error::Unsupported(format!(
            "HDF5 compound datatype {dtype}"
        )));
    }
    let mi = mi_type(re_t)?;
    let w = width(mi);
    let (mut real, mut imag) = (Vec::new(), Vec::new());
    for pair in raw.chunks_exact(2 * w) {
        real.extend_from_slice(&pair[..w]);
        imag.extend_from_slice(&pair[w..]);
    }
    Ok(Some((mi, real, imag)))
}

fn read_object(object: &Object, o: &Objects) -> Result<Value> {
    match object {
        Object::Group(g) => read_group(g, o),
        Object::Dataset(d) => read_dataset(d, o),
        _ => Err(Error::Unsupported(
            "HDF5 object that is neither a group nor a dataset".into(),
        )),
    }
}

/// An empty array: its dimensions are the data
fn read_empty(ds: &Dataset, class: &str, attrs: &Attrs) -> Result<Value> {
    let mut dims = usizes(ds)?;
    if dims.len() < 2 {
        dims = vec![0, 0];
    }
    Ok(match class {
        "char" => Value::Char(Char {
            dims,
            chars: Vec::new(),
        }),
        "cell" => Value::Cell(Cell {
            dims,
            cells: Vec::new(),
        }),
        "struct" => Value::Struct(Struct {
            dims,
            fields: attrs.fields().unwrap_or_default(),
            values: Vec::new(),
        }),
        "logical" => Value::Numeric(Numeric {
            dims,
            real: Data::UInt8(Vec::new()),
            imag: None,
            logical: true,
        }),
        // a placeholder MATLAB writes in `#refs#`
        "canonical empty" => Value::Numeric(Numeric {
            dims,
            real: Data::Double(Vec::new()),
            imag: None,
            logical: false,
        }),
        name => match numeric_class(name) {
            Some(class) => Value::Numeric(Numeric {
                dims,
                real: decode_numeric(class, MI_DOUBLE, &[], Endian::Little)?,
                imag: None,
                logical: false,
            }),
            None => Value::Unsupported {
                class: Class::Object,
                dims,
            },
        },
    })
}

fn read_dataset(ds: &Dataset, o: &Objects) -> Result<Value> {
    let attrs = Attrs(ds.attrs().map_err(h5)?);
    let class = attrs
        .class()
        .ok_or_else(|| malformed("dataset without a MATLAB_class attribute"))?
        .to_string();
    if attrs.has("MATLAB_empty") {
        return read_empty(ds, &class, &attrs);
    }
    let dims = matlab_dims(&ds.shape().map_err(h5)?);
    let dtype = ds.dtype().map_err(h5)?;
    // an object: a uint32 reference into the subsystem
    if attrs.uint("MATLAB_object_decode") == Some(3) && dtype == DType::U32 {
        let reference = Value::Numeric(Numeric {
            dims,
            real: decode_numeric(
                Class::UInt32,
                MI_UINT32,
                &ds.read_raw().map_err(h5)?,
                Endian::Little,
            )?,
            imag: None,
            logical: false,
        });
        return o.resolve(&class, &reference);
    }
    if dtype == DType::ObjectReference {
        if class != "cell" {
            return Ok(Value::Unsupported {
                class: Class::Object,
                dims,
            });
        }
        let cells = ds
            .dereference()
            .map_err(h5)?
            .into_iter()
            .map(|x| read_object(&x, o))
            .collect::<Result<Vec<_>>>()?;
        return Ok(Value::Cell(Cell { dims, cells }));
    }
    if matches!(dtype, DType::Compound(_)) {
        let raw = ds.read_raw().map_err(h5)?;
        let (mi, re, im) = split_complex(&dtype, &raw)?.expect("a compound datatype");
        drop(raw);
        let class = numeric_class(&class)
            .ok_or_else(|| Error::Unsupported(format!("complex {class} arrays")))?;
        return Ok(Value::Numeric(Numeric {
            dims,
            real: decode_numeric(class, mi, &re, Endian::Little)?,
            imag: Some(decode_numeric(class, mi, &im, Endian::Little)?),
            logical: false,
        }));
    }
    let data = read_data(ds, &dtype)?;
    let value = match class.as_str() {
        "char" => {
            let Data::UInt16(units) = into_class(data, Class::UInt16)? else {
                unreachable!()
            };
            Value::Char(Char {
                dims,
                chars: char::decode_utf16(units)
                    .collect::<std::result::Result<_, _>>()
                    .map_err(|_| Error::Char)?,
            })
        }
        "logical" => Value::Numeric(Numeric {
            dims,
            real: into_class(data, Class::UInt8)?,
            imag: None,
            logical: true,
        }),
        name => match numeric_class(name) {
            Some(class) => Value::Numeric(Numeric {
                dims,
                real: into_class(data, class)?,
                imag: None,
                logical: false,
            }),
            None => Value::Unsupported {
                class: Class::Object,
                dims,
            },
        },
    };
    if value.len() != value.dims().iter().product::<usize>() && value.as_char().is_none() {
        return Err(malformed(format!(
            "{class} data does not fit dimensions {:?}",
            value.dims()
        )));
    }
    Ok(value)
}

enum Member {
    Group(Group),
    Dataset(Dataset),
}

fn member(g: &Group, name: &str, datasets: &[String], groups: &[String]) -> Result<Member> {
    if datasets.iter().any(|d| d == name) {
        g.dataset(name).map(Member::Dataset).map_err(h5)
    } else if groups.iter().any(|d| d == name) {
        g.group(name).map(Member::Group).map_err(h5)
    } else {
        Err(malformed(format!("struct field {name} not found")))
    }
}

fn read_member(m: &Member, o: &Objects) -> Result<Value> {
    match m {
        Member::Group(g) => read_group(g, o),
        Member::Dataset(d) => read_dataset(d, o),
    }
}

fn read_group(g: &Group, o: &Objects) -> Result<Value> {
    let attrs = Attrs(g.attrs().map_err(h5)?);
    if let Some(nrows) = attrs.uint("MATLAB_sparse") {
        return read_sparse(g, nrows as usize, &attrs);
    }
    match attrs.class() {
        Some("struct") => read_struct(g, &attrs, o),
        Some("function_handle") => Ok(Value::Unsupported {
            class: Class::Function,
            dims: vec![1, 1],
        }),
        Some(_) => Ok(Value::Unsupported {
            class: Class::Object,
            dims: vec![1, 1],
        }),
        None => Err(malformed("group without a MATLAB_class attribute")),
    }
}

fn read_struct(g: &Group, attrs: &Attrs, o: &Objects) -> Result<Value> {
    let datasets = g.datasets().map_err(h5)?;
    let groups = g.groups().map_err(h5)?;
    // MATLAB omits the field list of single-field structs
    let fields = attrs.fields().unwrap_or_else(|| {
        let mut names: Vec<String> = datasets.iter().chain(&groups).cloned().collect();
        names.sort();
        names
    });
    let members = fields
        .iter()
        .map(|f| member(g, f, &datasets, &groups))
        .collect::<Result<Vec<_>>>()?;
    // a struct array stores each field as references to its values, without a class
    let mut refs = Vec::new();
    for m in &members {
        match m {
            Member::Dataset(d)
                if d.dtype().map_err(h5)? == DType::ObjectReference
                    && !d.attrs().map_err(h5)?.contains_key("MATLAB_class") =>
            {
                refs.push(d)
            }
            _ => break,
        }
    }
    if members.is_empty() || refs.len() < members.len() {
        let values = members
            .iter()
            .map(|m| read_member(m, o))
            .collect::<Result<Vec<_>>>()?;
        return Ok(Value::Struct(Struct {
            dims: vec![1, 1],
            fields,
            values,
        }));
    }
    let dims = matlab_dims(&refs[0].shape().map_err(h5)?);
    let nel: usize = dims.iter().product();
    let mut columns = Vec::with_capacity(refs.len());
    for d in refs {
        let objects = d.dereference().map_err(h5)?;
        if objects.len() != nel {
            return Err(malformed("struct array fields of different sizes"));
        }
        columns.push(objects.into_iter());
    }
    let mut values = Vec::with_capacity(nel * columns.len());
    for _ in 0..nel {
        for c in columns.iter_mut() {
            values.push(read_object(&c.next().unwrap(), o)?);
        }
    }
    Ok(Value::Struct(Struct {
        dims,
        fields,
        values,
    }))
}

fn read_sparse(g: &Group, nrows: usize, attrs: &Attrs) -> Result<Value> {
    let datasets = g.datasets().map_err(h5)?;
    let has = |name: &str| datasets.iter().any(|d| d == name);
    let col_ptrs = usizes(&g.dataset("jc").map_err(h5)?)?;
    let ncols = col_ptrs.len().saturating_sub(1);
    let nnz = col_ptrs.last().copied().unwrap_or(0);
    let mut row_indices = if has("ir") {
        usizes(&g.dataset("ir").map_err(h5)?)?
    } else {
        Vec::new()
    };
    let (mut real, mut imag) = (Vec::new(), None);
    if has("data") {
        let ds = g.dataset("data").map_err(h5)?;
        let dtype = ds.dtype().map_err(h5)?;
        let double = |data: Data| -> Result<Vec<f64>> {
            let Data::Double(v) = into_class(data, Class::Double)? else {
                unreachable!()
            };
            Ok(v)
        };
        if matches!(dtype, DType::Compound(_)) {
            let raw = ds.read_raw().map_err(h5)?;
            let (mi, re, im) = split_complex(&dtype, &raw)?.expect("a compound datatype");
            real = double(decode_numeric(Class::Double, mi, &re, Endian::Little)?)?;
            imag = Some(double(decode_numeric(
                Class::Double,
                mi,
                &im,
                Endian::Little,
            )?)?);
        } else {
            real = double(read_data(&ds, &dtype)?)?;
        }
    }
    // the stored arrays may hold more entries than are used
    row_indices.truncate(nnz);
    real.truncate(nnz);
    if let Some(im) = imag.as_mut() {
        im.truncate(nnz);
    }
    let mut sparse = Sparse::from_csc(nrows, ncols, col_ptrs, row_indices, real)
        .map_err(|e| malformed(e.to_string()))?;
    if imag.as_ref().is_some_and(|im| im.len() != sparse.nnz()) {
        return Err(malformed("sparse imaginary part too short"));
    }
    sparse.imag = imag;
    sparse.logical = attrs.class() == Some("logical");
    Ok(Value::Sparse(sparse))
}

/// The cells of the subsystem's `FileWrapper__` object: the objects `/#subsystem#/MCOS`
/// references, read on demand
struct Cells(Vec<Object>);

impl Cells {
    fn new(root: &Group) -> Result<Self> {
        let mcos = root
            .group(SUBSYSTEM)
            .and_then(|g| g.dataset("MCOS"))
            .map_err(h5)?;
        Ok(Self(mcos.dereference().map_err(h5)?))
    }
}

impl CellSource for Cells {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn cell(&self, index: usize, objs: &Objects) -> Result<Value> {
        let object = self
            .0
            .get(index)
            .ok_or_else(|| malformed(format!("subsystem cell {index} not found")))?;
        read_object(object, objs)
    }
}

/// Parses a v7.3 MAT-file; variables are returned in name order
///
/// The bytes are handed to the HDF5 reader, which holds them while the variables are read.
pub(crate) fn parse_file(bytes: Vec<u8>) -> Result<(String, Vec<(String, Value)>)> {
    let header = String::from_utf8_lossy(bytes.get(..116).unwrap_or_default())
        .trim_end_matches(['\0', ' '])
        .to_string();
    let file = File::from_bytes(bytes).map_err(h5)?;
    let root = file.root();
    // a subsystem that can't be decoded leaves the objects unsupported
    let cells = if root.groups().map_err(h5)?.iter().any(|g| g == SUBSYSTEM) {
        Cells::new(&root).ok()
    } else {
        None
    };
    let objs = cells
        .as_ref()
        .and_then(|c| Objects::new(c).ok())
        .unwrap_or_default();
    let mut vars = Vec::new();
    let context = |name: &str| {
        let name = name.to_string();
        move |e| Error::Variable {
            name,
            source: Box::new(e),
        }
    };
    // `#refs#` and `#subsystem#` are not variables
    for name in root.groups().map_err(h5)? {
        if !name.starts_with('#') {
            let value = root
                .group(&name)
                .map_err(h5)
                .and_then(|g| read_group(&g, &objs));
            vars.push((name.clone(), value.map_err(context(&name))?));
        }
    }
    for name in root.datasets().map_err(h5)? {
        if !name.starts_with('#') {
            let value = root
                .dataset(&name)
                .map_err(h5)
                .and_then(|d| read_dataset(&d, &objs));
            vars.push((name.clone(), value.map_err(context(&name))?));
        }
    }
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((header, vars))
}

// ------------------------------------------------------------------------------------------
// Writing
// ------------------------------------------------------------------------------------------

/// The root group or a group being built
trait Container {
    fn dataset(&mut self, name: &str) -> &mut DatasetBuilder;
    /// A new group, added with [Container::add] once built
    fn group(&mut self, name: &str) -> GroupBuilder;
    fn add(&mut self, group: FinishedGroup);
}
impl Container for FileBuilder {
    fn dataset(&mut self, name: &str) -> &mut DatasetBuilder {
        self.create_dataset(name)
    }
    fn group(&mut self, name: &str) -> GroupBuilder {
        self.create_group(name)
    }
    fn add(&mut self, group: FinishedGroup) {
        self.add_group(group)
    }
}
impl Container for GroupBuilder {
    fn dataset(&mut self, name: &str) -> &mut DatasetBuilder {
        self.create_dataset(name)
    }
    fn group(&mut self, name: &str) -> GroupBuilder {
        self.create_group(name)
    }
    fn add(&mut self, group: FinishedGroup) {
        self.add_group(group)
    }
}

/// Values referenced by cells and struct arrays, written into `/#refs#` afterwards
struct Refs<'v> {
    /// with whether the value is in the subsystem, where objects are plain references
    pending: VecDeque<(String, Pending<'v>, bool)>,
    count: usize,
}
enum Pending<'v> {
    Value(&'v Value),
    /// a 1xN cell array of these values
    Columns(&'v [Value]),
}
impl<'v> Refs<'v> {
    /// Queues `value` and returns the path it will be written at
    fn add(&mut self, value: &'v Value, raw: bool) -> String {
        self.queue(Pending::Value(value), raw)
    }
    fn queue(&mut self, value: Pending<'v>, raw: bool) -> String {
        // MATLAB names them a, b, ..., z, ba, bb, ...; `a` is its canonical empty array
        self.count += 1;
        let mut n = self.count;
        let mut name = Vec::new();
        loop {
            name.push(b'a' + (n % 26) as u8);
            n /= 26;
            if n == 0 {
                break;
            }
        }
        name.reverse();
        let name = String::from_utf8(name).unwrap();
        let path = format!("/{REFS}/{name}");
        self.pending.push_back((name, value, raw));
        path
    }
}

fn ascii(s: &str) -> AttrValue {
    AttrValue::AsciiString(s.into())
}

/// HDF5 shape from MATLAB dimensions
fn storage(dims: &[usize]) -> Vec<u64> {
    dims.iter().rev().map(|&d| d as u64).collect()
}

fn datatype(data: &Data) -> Datatype {
    match data {
        Data::Double(_) => hdf5_pure::make_f64_type(),
        Data::Single(_) => hdf5_pure::make_f32_type(),
        Data::Int8(_) => hdf5_pure::make_i8_type(),
        Data::UInt8(_) => hdf5_pure::make_u8_type(),
        Data::Int16(_) => hdf5_pure::make_i16_type(),
        Data::UInt16(_) => hdf5_pure::make_u16_type(),
        Data::Int32(_) => hdf5_pure::make_i32_type(),
        Data::UInt32(_) => hdf5_pure::make_u32_type(),
        Data::Int64(_) => hdf5_pure::make_i64_type(),
        Data::UInt64(_) => hdf5_pure::make_u64_type(),
    }
}

/// Interleaves real and imaginary data into a `{real, imag}` compound
fn complex(real: &Data, imag: &Data) -> Result<(Datatype, Vec<u8>)> {
    let t = datatype(real);
    let compound = CompoundTypeBuilder::new()
        .field("real", t.clone())
        .field("imag", t)
        .build()
        .map_err(h5)?;
    let (mi, re) = data_bytes(real);
    let (_, im) = data_bytes(imag);
    let w = width(mi);
    let mut raw = Vec::with_capacity(re.len() * 2);
    for (r, i) in re.chunks_exact(w).zip(im.chunks_exact(w)) {
        raw.extend_from_slice(r);
        raw.extend_from_slice(i);
    }
    Ok((compound, raw))
}

/// An empty array, stored as its dimensions
fn write_empty<'c>(
    c: &'c mut dyn Container,
    name: &str,
    class: &str,
    dims: &[usize],
) -> &'c mut DatasetBuilder {
    let dims: Vec<u64> = dims.iter().map(|&d| d as u64).collect();
    let ds = c.dataset(name);
    ds.with_u64_data(&dims).with_shape(&[dims.len() as u64]);
    ds.set_attr("MATLAB_class", ascii(class));
    ds.set_attr("MATLAB_empty", AttrValue::U8(1));
    ds
}

struct Writer<'v> {
    refs: Refs<'v>,
    objs: &'v Builder<'v>,
    /// writing the subsystem, where objects are plain references
    raw: bool,
}

impl<'v> Writer<'v> {
    fn value(&mut self, c: &mut dyn Container, name: &str, value: &'v Value) -> Result<()> {
        if value.dims().len() < 2 {
            return Err(Error::Rank(value.dims().len()));
        }
        match value {
            Value::Numeric(n) => {
                let class = if n.is_logical() {
                    "logical"
                } else {
                    class_name(n.class()).expect("a numeric class")
                };
                if n.real().is_empty() {
                    write_empty(c, name, class, n.dims());
                    return Ok(());
                }
                let (t, raw) = match n.imag() {
                    Some(imag) => complex(n.real(), imag)?,
                    None => (datatype(n.real()), data_bytes(n.real()).1),
                };
                let ds = c.dataset(name);
                ds.with_raw_data(t, raw, n.real().len() as u64)
                    .with_shape(&storage(n.dims()));
                ds.set_attr("MATLAB_class", ascii(class));
                if n.is_logical() {
                    ds.set_attr("MATLAB_int_decode", AttrValue::I32(1));
                }
            }
            Value::Char(ch) => {
                let (dims, units) = char_units(ch)?;
                if units.is_empty() {
                    write_empty(c, name, "char", &dims);
                    return Ok(());
                }
                let ds = c.dataset(name);
                ds.with_u16_data(&units).with_shape(&storage(&dims));
                ds.set_attr("MATLAB_class", ascii("char"));
                ds.set_attr("MATLAB_int_decode", AttrValue::I32(2));
            }
            Value::Cell(cell) => {
                if cell.cells().is_empty() {
                    write_empty(c, name, "cell", cell.dims());
                    return Ok(());
                }
                let paths: Vec<String> = cell
                    .cells()
                    .iter()
                    .map(|v| self.refs.add(v, self.raw))
                    .collect();
                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                let ds = c.dataset(name);
                ds.with_path_references(&paths)
                    .with_shape(&storage(cell.dims()));
                ds.set_attr("MATLAB_class", ascii("cell"));
            }
            Value::Struct(s) => {
                for f in s.fields() {
                    check_name(f)?;
                }
                let fields = AttrValue::VarLenAsciiCharArray(s.fields().to_vec());
                let nel: usize = s.dims().iter().product();
                if nel == 0 {
                    let ds = write_empty(c, name, "struct", s.dims());
                    if !s.fields().is_empty() {
                        ds.set_attr("MATLAB_fields", fields);
                    }
                    return Ok(());
                }
                let mut g = c.group(name);
                if nel == 1 {
                    for (f, v) in s.fields().iter().zip(&s.values) {
                        self.value(&mut g, f, v)?;
                    }
                } else {
                    if s.fields().is_empty() {
                        return Err(Error::Unsupported(
                            "writing struct arrays without fields to v7.3 files".into(),
                        ));
                    }
                    let nf = s.fields().len();
                    for (k, f) in s.fields().iter().enumerate() {
                        let paths: Vec<String> = (0..nel)
                            .map(|i| self.refs.add(&s.values[i * nf + k], self.raw))
                            .collect();
                        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                        g.create_dataset(f)
                            .with_path_references(&paths)
                            .with_shape(&storage(s.dims()));
                    }
                }
                g.set_attr("MATLAB_class", ascii("struct"));
                if !s.fields().is_empty() {
                    g.set_attr("MATLAB_fields", fields);
                }
                c.add(g.finish());
            }
            Value::Sparse(s) => {
                let mut g = c.group(name);
                let index = |v: &[usize]| -> Vec<u64> { v.iter().map(|&i| i as u64).collect() };
                if s.nnz() > 0 {
                    let ds = g.create_dataset("data");
                    if s.is_logical() {
                        ds.with_u8_data(&vec![1u8; s.nnz()]);
                    } else if let Some(imag) = s.imag() {
                        let (t, raw) = complex(
                            &Data::Double(s.real().to_vec()),
                            &Data::Double(imag.to_vec()),
                        )?;
                        ds.with_raw_data(t, raw, s.nnz() as u64);
                    } else {
                        ds.with_f64_data(s.real());
                    }
                    let ds = g.create_dataset("ir");
                    ds.with_u64_data(&index(s.row_indices()));
                }
                let ds = g.create_dataset("jc");
                ds.with_u64_data(&index(s.col_ptrs()));
                g.set_attr(
                    "MATLAB_class",
                    ascii(if s.is_logical() { "logical" } else { "double" }),
                );
                g.set_attr("MATLAB_sparse", AttrValue::U64(s.nrows() as u64));
                if s.is_logical() {
                    g.set_attr("MATLAB_int_decode", AttrValue::I32(1));
                }
                c.add(g.finish());
            }
            Value::String(_) | Value::Table(_) => {
                let reference = self.objs.reference(value);
                let r = reference.as_numeric().expect("a uint32 array");
                let ds = c.dataset(name);
                ds.with_raw_data(datatype(r.real()), data_bytes(r.real()).1, 6)
                    .with_shape(&storage(r.dims()));
                if self.raw {
                    ds.set_attr("MATLAB_class", ascii("uint32"));
                } else {
                    let class = if value.as_table().is_some() {
                        "table"
                    } else {
                        "string"
                    };
                    ds.set_attr("MATLAB_class", ascii(class));
                    ds.set_attr("MATLAB_object_decode", AttrValue::I32(3));
                }
            }
            Value::Unsupported { class, .. } => {
                return Err(Error::Unsupported(format!("writing {class} arrays")));
            }
        }
        Ok(())
    }
}

/// Writes a v7.3 MAT-file, uncompressed
///
/// MATLAB's `load` refuses files in the HDF5 1.10 format (version 3 superblock), and
/// hdf5-pure needs that format for chunked, hence compressed, datasets: the file is
/// limited to the 1.8 format and its datasets are stored contiguously.
pub(crate) fn write_file<W: Write>(w: &mut W, vars: &[(String, Value)]) -> Result<()> {
    let mut file = FileBuilder::new();
    file.with_libver_bounds(LibVer::Earliest, LibVer::V18)
        .with_userblock(UserblockSize::MIN)
        .with_userblock_content(&header_for(
            0x0200,
            "MATLAB 7.3 MAT-file",
            " HDF5 schema 1.00 .",
        ));
    let objs = Builder::new(vars.iter().map(|(_, v)| v));
    let cells = objs.cells();
    let mut writer = Writer {
        refs: Refs {
            pending: VecDeque::new(),
            count: 0,
        },
        objs: &objs,
        raw: false,
    };
    for (name, value) in vars {
        check_name(name)?;
        writer
            .value(&mut file, name, value)
            .map_err(|e| Error::Variable {
                name: name.clone(),
                source: Box::new(e),
            })?;
    }
    if !cells.is_empty() {
        let paths: Vec<String> = cells
            .iter()
            .map(|v| match v {
                CellValue::Owned(v) => writer.refs.add(v, true),
                CellValue::Borrowed(v) => writer.refs.add(v, true),
                CellValue::Columns(c) => writer.refs.queue(Pending::Columns(c), true),
            })
            .collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut g = file.create_group(SUBSYSTEM);
        let ds = g.create_dataset("MCOS");
        ds.with_path_references(&paths)
            .with_shape(&storage(&[cells.len(), 1]));
        ds.set_attr("MATLAB_class", ascii("FileWrapper__"));
        ds.set_attr("MATLAB_object_decode", AttrValue::I32(3));
        file.add_group(g.finish());
    }
    if !writer.refs.pending.is_empty() {
        let mut refs = file.create_group(REFS);
        write_empty(&mut refs, "a", "canonical empty", &[0, 0]);
        // elements may reference more elements
        while let Some((name, value, raw)) = writer.refs.pending.pop_front() {
            writer.raw = raw;
            match value {
                Pending::Value(value) => writer.value(&mut refs, &name, value)?,
                Pending::Columns([]) => {
                    write_empty(&mut refs, &name, "cell", &[1, 0]);
                }
                Pending::Columns(columns) => {
                    let paths: Vec<String> =
                        columns.iter().map(|v| writer.refs.add(v, raw)).collect();
                    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                    let ds = refs.create_dataset(&name);
                    ds.with_path_references(&paths)
                        .with_shape(&storage(&[1, columns.len()]));
                    ds.set_attr("MATLAB_class", ascii("cell"));
                }
            }
        }
        file.add_group(refs.finish());
    }
    w.write_all(&file.finish().map_err(h5)?)?;
    Ok(())
}
