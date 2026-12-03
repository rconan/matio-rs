//! MATLAB class objects (MCOS): `string` arrays and tables
//!
//! A MATLAB object is stored as a reference, a `uint32` array
//! `[0xDD000000, ndims, dims..., object ids..., class id]`, into the file's subsystem. The
//! subsystem holds a `FileWrapper__` object: a cell array whose first cell is a metadata
//! blob, whose next cells are the property values of every object, and whose last cell
//! holds the default property values of each class.
//!
//! The metadata blob starts with a version, the number of names and 8 offsets, followed by
//! the NUL-terminated names (padded to 8 bytes) and these regions:
//! 1. classes: `[package name, class name, 0, 0]` (1-based name indices), from class id 0
//! 2. properties of objects saved by `saveobj`, from id 0: `[n, (name, type, value) x n]`
//!    padded to an even number of words; type 1 means cell `value + 2`
//! 3. objects, from id 0: `[class id, 0, 0, saveobj id, normal object id, dependency id]`
//! 4. properties of the other (normal) objects, laid out like region 2
//! 5. one `[0, 0]` entry per normal object, from id 0
//! 6. and 7. other data, unused here
//!
//! Properties missing from an object take the default of its class.
//!
//! A `string` array is one object, whatever its size, with a single property `any`: a
//! `uint64` array `[1, ndims, dims..., length of each string (u64::MAX: <missing>),
//! UTF-16 code units packed 4 per word]`.
//!
//! A table is a normal object with the properties `data` (a 1xN cell of the columns),
//! `ndims`, `nrows`, `rownames`, `nvars`, `varnames` and `props` (its metadata struct).

use super::value::{Cell, Char, Class, Data, DateTime, Numeric, StringArray, Struct, Table, Value};
use super::{Error, Result};
use std::cell::Cell as Counter;
use std::collections::HashMap;

/// First word of an object reference
pub(crate) const MAGIC: u32 = 0xDD00_0000;
/// Version of the metadata blob written
const VERSION: u32 = 4;
const MISSING: u64 = u64::MAX;
/// Nesting limit of objects within objects
const MAX_DEPTH: usize = 64;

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

/// Builds a table from the properties of a table object
fn decode_table(props: &HashMap<String, Value>) -> Result<Table> {
    let get = |name: &str| props.get(name);
    let columns = match get("data") {
        Some(Value::Cell(c)) => c.cells.clone(),
        None => Vec::new(),
        Some(v) => return Err(malformed(format!("table data of class {}", v.class()))),
    };
    let names: Vec<String> = match get("varnames") {
        Some(v) if !v.is_empty() => Vec::<String>::try_from(v)?,
        _ => Vec::new(),
    };
    if names.len() != columns.len() {
        return Err(malformed(format!(
            "{} table variable names for {} variables",
            names.len(),
            columns.len()
        )));
    }
    let nrows = match get("nrows") {
        Some(v) => f64::try_from(v)? as usize,
        None => columns.first().map_or(0, |c| c.dims()[0]),
    };
    let row_names = match get("rownames") {
        Some(v) if !v.is_empty() => Vec::<String>::try_from(v)?,
        _ => Vec::new(),
    };
    Ok(Table {
        dims: vec![nrows, columns.len()],
        names,
        columns,
        row_names,
        props: get("props").cloned().map(Box::new),
    })
}

/// Builds a datetime array from the properties of a datetime object
fn decode_datetime(props: &HashMap<String, Value>) -> Result<DateTime> {
    let text = |name: &str| -> Result<String> {
        match props.get(name) {
            Some(v) if !v.is_empty() => String::try_from(v),
            _ => Ok(String::new()),
        }
    };
    let (dims, millis, fraction) = match props.get("data") {
        Some(Value::Numeric(Numeric {
            dims,
            real: Data::Double(re),
            imag,
            ..
        })) => {
            let fraction = match imag {
                Some(Data::Double(im)) => Some(im.clone()),
                None => None,
                Some(d) => return Err(malformed(format!("datetime data of class {}", d.class()))),
            };
            (dims.clone(), re.clone(), fraction)
        }
        None => (vec![0, 0], vec![], None),
        Some(v) => return Err(malformed(format!("datetime data of class {}", v.class()))),
    };
    Ok(DateTime {
        dims,
        millis,
        fraction,
        time_zone: text("tz")?,
        format: text("fmt")?,
    })
}

/// The cells of a subsystem's `FileWrapper__` object, decoded on demand
///
/// Each format implements it: cells may hold objects, which `objs` resolves.
pub(crate) trait CellSource {
    fn len(&self) -> usize;
    fn cell(&self, index: usize, objs: &Objects) -> Result<Value>;
}

/// The decoded metadata of a file's subsystem
struct Metadata<'s> {
    source: &'s dyn CellSource,
    names: Vec<String>,
    /// class name of each class id
    classes: Vec<Option<String>>,
    /// `[class id, 0, 0, saveobj id, normal object id, dependency id]` of each object id
    objects: Vec<[u32; 6]>,
    saveobj: Vec<Vec<(u32, u32, u32)>>,
    normal: Vec<Vec<(u32, u32, u32)>>,
    /// default property values of each class id
    defaults: Vec<Vec<(String, Value)>>,
}

/// The objects of a file's subsystem
#[derive(Default)]
pub(crate) struct Objects<'s> {
    meta: Option<Metadata<'s>>,
    depth: Counter<usize>,
}

impl<'s> Objects<'s> {
    /// Decodes the metadata of the cells of a `FileWrapper__` object
    pub(crate) fn new(source: &'s dyn CellSource) -> Result<Self> {
        let none = Objects::default();
        let meta = match source.cell(0, &none)? {
            Value::Numeric(Numeric {
                real: Data::UInt8(meta),
                ..
            }) => meta,
            _ => return Err(malformed("missing metadata")),
        };
        if meta.len() < 40 {
            return Err(malformed("metadata too short"));
        }
        let head = words(&meta[..40]);
        let nnames = head[1] as usize;
        let mut offsets: Vec<usize> = head[2..10].iter().map(|&o| o as usize).collect();
        if offsets.windows(2).any(|w| w[0] > w[1]) || offsets[0] < 40 || offsets[7] > meta.len() {
            return Err(malformed("invalid metadata offsets"));
        }
        offsets.insert(0, 40);
        let names: Vec<String> = meta[40..offsets[1]]
            .split(|&b| b == 0)
            .take(nnames)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .collect();
        let region = |k: usize| words(&meta[offsets[k]..offsets[k + 1]]);
        let name = |i: u32| {
            (i as usize)
                .checked_sub(1)
                .and_then(|i| names.get(i))
                .cloned()
        };
        let classes = region(1)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| name(c[1]))
            .collect();
        let objects = region(3).as_chunks::<6>().0.to_vec();
        let saveobj = properties(&region(2))?;
        let normal = properties(&region(4))?;
        // the last cell holds a struct of default property values per class
        let defaults = match source.len().checked_sub(1).map(|k| source.cell(k, &none)) {
            Some(Ok(Value::Cell(c))) => c
                .cells
                .into_iter()
                .map(|d| match d {
                    Value::Struct(s) if s.len() == 1 => {
                        s.fields.into_iter().zip(s.values).collect()
                    }
                    _ => Vec::new(),
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(Self {
            meta: Some(Metadata {
                source,
                names,
                classes,
                objects,
                saveobj,
                normal,
                defaults,
            }),
            depth: Counter::new(0),
        })
    }

    /// The properties of object `id`: its class name and the property values
    fn properties(&self, m: &Metadata, id: u32) -> Result<(String, HashMap<String, Value>)> {
        let &[class, _, _, save_id, norm_id, _] = m
            .objects
            .get(id as usize)
            .ok_or_else(|| malformed(format!("object {id} not found")))?;
        let class_name = m
            .classes
            .get(class as usize)
            .cloned()
            .flatten()
            .unwrap_or_default();
        let mut values: HashMap<String, Value> = m
            .defaults
            .get(class as usize)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let props = if save_id > 0 {
            m.saveobj.get(save_id as usize)
        } else {
            m.normal.get(norm_id as usize)
        };
        for &(name, kind, value) in props.into_iter().flatten() {
            let Some(name) = (name as usize).checked_sub(1).and_then(|i| m.names.get(i)) else {
                return Err(malformed(format!("property name {name} not found")));
            };
            let v = match kind {
                1 => self.nested(m, m.source.cell(value as usize + 2, self)?)?,
                // a name
                0 => match (value as usize).checked_sub(1).and_then(|i| m.names.get(i)) {
                    Some(n) => Value::from(n.as_str()),
                    None => return Err(malformed(format!("property value name {value}"))),
                },
                // a logical
                2 => Value::from(value != 0),
                k => return Err(malformed(format!("property type {k}"))),
            };
            values.insert(name.clone(), v);
        }
        Ok((class_name, values))
    }

    /// Resolves the objects nested in a property value: within the subsystem, objects are
    /// plain `uint32` references, whose last word is the class id
    fn nested(&self, m: &Metadata, value: Value) -> Result<Value> {
        Ok(match value {
            Value::Numeric(Numeric {
                real: Data::UInt32(ref r),
                imag: None,
                ..
            }) if r.len() >= 6 && r[0] == MAGIC => {
                let class = m
                    .classes
                    .get(*r.last().unwrap() as usize)
                    .cloned()
                    .flatten();
                self.resolve(class.as_deref().unwrap_or_default(), &value)?
            }
            Value::Cell(mut c) => {
                c.cells = c
                    .cells
                    .into_iter()
                    .map(|v| self.nested(m, v))
                    .collect::<Result<_>>()?;
                Value::Cell(c)
            }
            Value::Struct(mut s) => {
                s.values = s
                    .values
                    .into_iter()
                    .map(|v| self.nested(m, v))
                    .collect::<Result<_>>()?;
                Value::Struct(s)
            }
            v => v,
        })
    }

    fn object(&self, id: u32) -> Result<Value> {
        let Some(m) = &self.meta else {
            return Ok(Value::Unsupported {
                class: Class::Object,
                dims: vec![1, 1],
            });
        };
        let depth = self.depth.get();
        if depth >= MAX_DEPTH {
            return Err(malformed("objects nested too deeply"));
        }
        self.depth.set(depth + 1);
        let decoded = self.properties(m, id).and_then(|(class, props)| {
            Ok(match class.as_str() {
                "string" => match props.get("any") {
                    Some(Value::Numeric(Numeric {
                        real: Data::UInt64(words),
                        ..
                    })) => Value::String(decode_string(words)?),
                    _ => return Err(malformed("string data not found")),
                },
                "table" => Value::Table(decode_table(&props)?),
                "datetime" => Value::DateTime(decode_datetime(&props)?),
                _ => Value::Unsupported {
                    class: Class::Object,
                    dims: vec![1, 1],
                },
            })
        });
        self.depth.set(depth);
        decoded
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
            ("string" | "table" | "datetime", [id, _class_id])
                if dims.iter().product::<usize>() == 1 =>
            {
                self.object(*id)
            }
            _ => Ok(unsupported(dims)),
        }
    }
}

// ------------------------------------------------------------------------------------------
// Writing
// ------------------------------------------------------------------------------------------

/// A cell of the `FileWrapper__` object to write
pub(crate) enum CellValue<'v> {
    Owned(Value),
    Borrowed(&'v Value),
    /// a 1xN cell array of borrowed values (the columns of a table)
    Columns(&'v [Value]),
}

enum Object<'v> {
    String(&'v StringArray),
    Table(&'v Table),
    DateTime(&'v DateTime),
}

impl Object<'_> {
    fn class(&self) -> &'static str {
        match self {
            Object::String(_) => "string",
            Object::Table(_) => "table",
            Object::DateTime(_) => "datetime",
        }
    }
}

/// The class name of a value written as an object
pub(crate) fn object_class(value: &Value) -> Option<&'static str> {
    Some(match value {
        Value::String(_) => "string",
        Value::Table(_) => "table",
        Value::DateTime(_) => "datetime",
        _ => return None,
    })
}

/// The address identifying an object value
fn key(value: &Value) -> *const () {
    match value {
        Value::String(s) => s as *const StringArray as *const (),
        Value::Table(t) => t as *const Table as *const (),
        Value::DateTime(t) => t as *const DateTime as *const (),
        _ => unreachable!("not an object"),
    }
}

/// The default property values of a class, as MATLAB writes them
fn class_defaults(class: &str) -> Value {
    let empty_char = || {
        Value::Char(Char {
            dims: vec![0, 0],
            chars: vec![],
        })
    };
    let (fields, values): (Vec<&str>, Vec<Value>) = match class {
        "table" => (
            vec!["data"],
            vec![Value::Cell(Cell {
                dims: vec![1, 0],
                cells: vec![],
            })],
        ),
        "datetime" => (vec!["fmt", "tz"], vec![empty_char(), empty_char()]),
        _ => return empty_struct(vec![1, 0]),
    };
    Value::Struct(Struct {
        dims: vec![1, 1],
        fields: fields.into_iter().map(String::from).collect(),
        values,
    })
}

/// The objects of the variables being written: their ids and the subsystem cells
pub(crate) struct Builder<'v> {
    /// object id (from 1) and class id of each object, by address
    ids: HashMap<*const (), (u32, u32)>,
    objects: Vec<Object<'v>>,
    cells: Vec<CellValue<'v>>,
}

fn numeric(dims: Vec<usize>, real: Data) -> Value {
    Value::Numeric(Numeric {
        dims,
        real,
        imag: None,
        logical: false,
    })
}

fn empty_struct(dims: Vec<usize>) -> Value {
    Value::Struct(Struct {
        dims,
        fields: vec![],
        values: vec![],
    })
}

fn char_cell(names: &[String], dims: Vec<usize>) -> Value {
    Value::Cell(Cell {
        dims,
        cells: names.iter().map(|n| Value::from(n.as_str())).collect(),
    })
}

/// The table metadata MATLAB writes for a table without any set
fn default_table_props() -> Value {
    let empty_char = || {
        Value::Char(Char {
            dims: vec![0, 0],
            chars: vec![],
        })
    };
    let empty_cell = || {
        Value::Cell(Cell {
            dims: vec![0, 0],
            cells: vec![],
        })
    };
    let fields: Vec<(&str, Value)> = vec![
        ("useVariableNamesOriginal", false.into()),
        ("useDimensionNamesOriginal", false.into()),
        ("CustomProps", empty_struct(vec![1, 1])),
        ("VariableCustomProps", empty_struct(vec![1, 1])),
        ("versionSavedFrom", 4f64.into()),
        ("minCompatibleVersion", 1f64.into()),
        ("incompatibilityMsg", empty_char()),
        ("VersionSavedFrom", 4f64.into()),
        ("Description", empty_char()),
        ("VariableNamesOriginal", empty_cell()),
        (
            "DimensionNames",
            char_cell(&["Row".into(), "Variables".into()], vec![1, 2]),
        ),
        ("DimensionNamesOriginal", empty_cell()),
        ("UserData", numeric(vec![0, 0], Data::Double(vec![]))),
        ("VariableDescriptions", empty_cell()),
        ("VariableUnits", empty_cell()),
        ("VariableContinuity", empty_cell()),
    ];
    Value::Struct(Struct {
        dims: vec![1, 1],
        fields: fields.iter().map(|(n, _)| n.to_string()).collect(),
        values: fields.into_iter().map(|(_, v)| v).collect(),
    })
}

/// Appends the property list of a normal object, and its values to the cells
fn add_normal<'v>(
    normal: &mut Vec<u32>,
    cells: &mut Vec<CellValue<'v>>,
    name: &mut impl FnMut(&str) -> u32,
    props: Vec<(&str, CellValue<'v>)>,
) {
    normal.push(props.len() as u32);
    for (p, v) in props {
        normal.extend([name(p), 1, cells.len() as u32 - 2]);
        cells.push(v);
    }
    if normal.len() % 2 == 1 {
        normal.push(0); // padded to 8 bytes
    }
}

/// The properties of a table object, in MATLAB's order
const TABLE_PROPERTIES: [&str; 7] = [
    "data", "ndims", "nrows", "rownames", "nvars", "varnames", "props",
];

impl<'v> Builder<'v> {
    /// Collects the objects of the variables, depth first, and builds the subsystem cells
    pub(crate) fn new(values: impl IntoIterator<Item = &'v Value>) -> Self {
        let mut b = Self {
            ids: HashMap::new(),
            objects: Vec::new(),
            cells: Vec::new(),
        };
        for v in values {
            b.collect(v);
        }
        if !b.objects.is_empty() {
            b.build_cells();
        }
        b
    }
    fn add(&mut self, key: *const (), object: Object<'v>) {
        let classes = self.classes();
        let class = match classes.iter().position(|&c| c == object.class()) {
            Some(i) => i + 1,
            None => classes.len() + 1,
        } as u32;
        self.objects.push(object);
        self.ids.insert(key, (self.objects.len() as u32, class));
    }
    fn collect(&mut self, value: &'v Value) {
        match value {
            Value::String(s) => self.add(s as *const StringArray as *const (), Object::String(s)),
            Value::Table(t) => {
                self.add(t as *const Table as *const (), Object::Table(t));
                t.columns.iter().for_each(|v| self.collect(v));
                if let Some(p) = &t.props {
                    self.collect(p);
                }
            }
            Value::DateTime(t) => self.add(key(value), Object::DateTime(t)),
            Value::Cell(c) => c.cells.iter().for_each(|v| self.collect(v)),
            Value::Struct(s) => s.values.iter().for_each(|v| self.collect(v)),
            _ => (),
        }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
    /// The object reference of a collected object, a 6x1 `uint32` array
    pub(crate) fn reference(&self, value: &Value) -> Value {
        let (id, class) = self.ids[&key(value)];
        numeric(vec![6, 1], Data::UInt32(vec![MAGIC, 2, 1, 1, id, class]))
    }
    /// The cells of the `FileWrapper__` object, after the metadata
    pub(crate) fn cells(&self) -> &[CellValue<'v>] {
        &self.cells
    }
    /// Class names in class id order
    fn classes(&self) -> Vec<&'static str> {
        let mut classes = Vec::new();
        for o in &self.objects {
            if !classes.contains(&o.class()) {
                classes.push(o.class());
            }
        }
        classes
    }
    fn build_cells(&mut self) {
        let mut cells: Vec<CellValue<'v>> = vec![
            CellValue::Owned(numeric(vec![0, 0], Data::Double(vec![]))), // the metadata, below
            CellValue::Owned(numeric(vec![0, 0], Data::Double(vec![]))),
        ];
        // names: property names, then class names
        let mut names: Vec<String> = Vec::new();
        let mut name = |n: &str| -> u32 {
            match names.iter().position(|m| m == n) {
                Some(i) => i as u32 + 1,
                None => {
                    names.push(n.to_string());
                    names.len() as u32
                }
            }
        };
        let (mut saveobj, mut normal, mut objects) = (vec![0u32, 0], vec![0u32, 0], vec![0u32; 6]);
        let (mut n_save, mut n_normal) = (0, 0);
        let any_normal = self.objects.iter().any(|o| !matches!(o, Object::String(_)));
        let classes = self.classes();
        for o in &self.objects {
            let class = classes.iter().position(|&c| c == o.class()).unwrap() as u32 + 1;
            match *o {
                Object::String(s) => {
                    n_save += 1;
                    let cell = cells.len() as u32 - 2;
                    cells.push(CellValue::Owned(numeric(
                        vec![1, encode_string(s).len()],
                        Data::UInt64(encode_string(s)),
                    )));
                    saveobj.extend([1, name("any"), 1, cell]);
                    // MATLAB's string-only files point the dependency at the object itself
                    let dep = if any_normal { 0 } else { n_save };
                    objects.extend([class, 0, 0, n_save, 0, dep]);
                }
                Object::Table(t) => {
                    let props: [CellValue<'v>; 7] = [
                        CellValue::Columns(&t.columns),
                        CellValue::Owned(2f64.into()),
                        CellValue::Owned((t.nrows() as f64).into()),
                        CellValue::Owned(if t.row_names.is_empty() {
                            Value::Cell(Cell {
                                dims: vec![0, 0],
                                cells: vec![],
                            })
                        } else {
                            char_cell(&t.row_names, vec![t.row_names.len(), 1])
                        }),
                        CellValue::Owned((t.columns.len() as f64).into()),
                        CellValue::Owned(char_cell(&t.names, vec![1, t.names.len()])),
                        match &t.props {
                            Some(p) => CellValue::Borrowed(p),
                            None => CellValue::Owned(default_table_props()),
                        },
                    ];
                    let props: Vec<(&str, CellValue<'v>)> =
                        TABLE_PROPERTIES.into_iter().zip(props).collect();
                    n_normal += 1;
                    add_normal(&mut normal, &mut cells, &mut name, props);
                    objects.extend([class, 0, 0, 0, n_normal, n_normal]);
                }
                Object::DateTime(t) => {
                    let data = Value::Numeric(Numeric {
                        dims: t.dims.clone(),
                        real: Data::Double(t.millis.clone()),
                        imag: t.fraction.clone().map(Data::Double),
                        logical: false,
                    });
                    // the time zone and format are only stored when set
                    let mut props = vec![("data", CellValue::Owned(data))];
                    if !t.time_zone.is_empty() {
                        props.push(("tz", CellValue::Owned(t.time_zone.as_str().into())));
                    }
                    if !t.format.is_empty() {
                        props.push(("fmt", CellValue::Owned(t.format.as_str().into())));
                    }
                    n_normal += 1;
                    add_normal(&mut normal, &mut cells, &mut name, props);
                    objects.extend([class, 0, 0, 0, n_normal, n_normal]);
                }
            }
        }
        let class_names: Vec<u32> = classes.iter().flat_map(|c| [0, name(c), 0, 0]).collect();
        // per class, including the class 0 placeholder: no defaults, then the defaults
        let defaults = |with: bool| {
            let mut d = vec![empty_struct(vec![1, 0])];
            for c in &classes {
                d.push(if with {
                    class_defaults(c)
                } else {
                    empty_struct(vec![1, 0])
                });
            }
            Value::Cell(Cell {
                dims: vec![d.len(), 1],
                cells: d,
            })
        };
        cells.push(CellValue::Owned(defaults(false)));
        cells.push(CellValue::Owned(numeric(
            vec![classes.len() + 1, 1],
            Data::Int32(vec![0; classes.len() + 1]),
        )));
        cells.push(CellValue::Owned(defaults(true)));

        let mut padded = names.join("\0").into_bytes();
        padded.push(0);
        padded.resize(padded.len().next_multiple_of(8), 0);
        let mut class_region = vec![0u32; 4];
        class_region.extend(class_names);
        let regions: [Vec<u32>; 7] = [
            class_region,
            if n_save > 0 { saveobj } else { vec![] },
            objects,
            normal,
            if n_normal > 0 {
                vec![0; 2 * (n_normal as usize + 1)]
            } else {
                vec![]
            },
            vec![],
            vec![0, 0],
        ];
        let mut offsets = Vec::with_capacity(8);
        let mut at = 40 + padded.len();
        for r in &regions {
            offsets.push(at as u32);
            at += 4 * r.len();
        }
        // the start of each region, then the end of the last one
        offsets.push(at as u32);
        let mut meta: Vec<u8> = [VERSION, names.len() as u32]
            .into_iter()
            .chain(offsets)
            .flat_map(u32::to_le_bytes)
            .collect();
        meta.extend(padded);
        for r in regions {
            meta.extend(r.into_iter().flat_map(u32::to_le_bytes));
        }
        cells[0] = CellValue::Owned(numeric(vec![meta.len(), 1], Data::UInt8(meta)));
        self.cells = cells;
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
        let b = Builder::new(&strings);
        let CellValue::Owned(Value::Numeric(Numeric {
            real: Data::UInt8(meta),
            ..
        })) = &b.cells()[0]
        else {
            panic!("no metadata")
        };
        assert_eq!(meta.len(), 536);
        let w = words(meta);
        assert_eq!(w[..10], [4, 2, 56, 88, 256, 520, 528, 528, 528, 536]);
        assert_eq!(b.cells().len(), 15);
    }
}
