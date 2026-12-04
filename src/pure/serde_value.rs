//! serde support: converting Rust types to and from [Value]
//!
//! | Rust                                      | MATLAB                                   |
//! |-------------------------------------------|------------------------------------------|
//! | `bool`, integers, floats                  | 1x1 logical or numeric of the same class |
//! | sequence of same-class numbers / `bool`s  | 1xN numeric or logical row vector        |
//! | sequence of structs with the same fields  | 1xN struct array                         |
//! | any other sequence or tuple               | 1xN cell array                           |
//! | struct, map with string keys              | 1x1 struct                               |
//! | `String`, `&str`, `char`                  | char row vector                          |
//! | `None`, `()`, unit struct                 | `[]` (0x0 double)                        |
//! | unit enum variant                         | char row vector with the variant name    |
//! | other enum variants                       | 1x1 struct `{Variant: data}`             |
//!
//! Deserializing is lenient on numeric classes, since MATLAB saves numbers as `double` by
//! default: any real numeric scalar converts to a Rust number if the value is exactly
//! representable (`3.0` into `u8` works, `2.5` or `300` does not). Arrays are read
//! column-major, and sparse arrays as their dense column-major values. `[]` deserializes
//! as `None`, so `Some(vec![])` round-trips as `None`. Use [Sparse](super::Sparse) through
//! [Value] to keep a sparse array sparse. MATLAB `string` arrays deserialize like char
//! arrays (into `String`, `Vec<String>`, ...), with `<missing>` as `None`; strings are
//! serialized as char arrays. A table deserializes as a sequence of rows (`Vec<Row>`, each
//! row a struct of the columns' values) or as a struct or map of its columns. A datetime
//! deserializes as its milliseconds since 1970-01-01 (see [DateTime](super::DateTime)).

use super::value::{Cell, Char, Data, DateTime, Numeric, StringArray, Struct, Table, Value};
use super::{Error, Result};
use serde::{
    de::{self, DeserializeOwned, DeserializeSeed, IntoDeserializer, Visitor},
    ser::{self, Serialize},
};
use std::fmt::Display;

impl ser::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        Error::Serde(msg.to_string())
    }
}
impl de::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        Error::Serde(msg.to_string())
    }
}

/// Converts a Rust value into a MATLAB [Value]
pub fn to_value<T: Serialize + ?Sized>(value: &T) -> Result<Value> {
    value.serialize(ValueSerializer)
}

/// Converts a MATLAB [Value] into a Rust value
pub fn from_value<T: DeserializeOwned>(value: Value) -> Result<T> {
    T::deserialize(value)
}

fn mismatch(expected: impl ToString, found: &Value) -> Error {
    Error::TypeMismatch {
        expected: expected.to_string(),
        found: found.class().to_string(),
    }
}

/// MATLAB `[]`
fn empty() -> Value {
    Numeric::new(vec![0, 0], Vec::<f64>::new()).unwrap().into()
}

fn is_empty_numeric(v: &Value) -> bool {
    matches!(v, Value::Numeric(n) if n.real().is_empty())
}

/// 1x1 struct `{name: value}`, the representation of a non-unit enum variant
fn single_field(name: &str, value: Value) -> Result<Value> {
    Ok(Struct::from_fields([(name, value)])?.into())
}

/// Real 1x1 numeric array
fn as_scalar(v: &Value) -> Option<&Numeric> {
    v.as_numeric()
        .filter(|n| !n.is_complex() && n.dims() == [1, 1])
}

fn concat(parts: &[&Data]) -> Data {
    macro_rules! cat {
        ($($v:ident),+) => {
            match parts[0] {
                $(Data::$v(_) => Data::$v(
                    parts
                        .iter()
                        .flat_map(|d| match d {
                            Data::$v(x) => x.iter().copied(),
                            _ => unreachable!("same class checked by the caller"),
                        })
                        .collect(),
                ),)+
            }
        };
    }
    cat!(
        Double, Single, Int8, UInt8, Int16, UInt16, Int32, UInt32, Int64, UInt64
    )
}

/// Packs serialized elements into the most specific MATLAB array
fn seq_value(items: Vec<Value>) -> Result<Value> {
    if items.is_empty() {
        return Ok(empty());
    }
    // numbers or bools of a single class: a row vector
    if let Some(first) = as_scalar(&items[0]) {
        let (class, logical) = (first.class(), first.is_logical());
        let same = |v: &Value| {
            as_scalar(v).is_some_and(|n| n.class() == class && n.is_logical() == logical)
        };
        if items.iter().all(same) {
            let parts: Vec<&Data> = items
                .iter()
                .map(|v| v.as_numeric().unwrap().real())
                .collect();
            let mut row = Numeric::row(concat(&parts));
            row.logical = logical;
            return Ok(row.into());
        }
    }
    // scalar structs with the same fields: a struct array
    if let Some(first) = items[0].as_struct().filter(|s| s.dims() == [1, 1]) {
        let fields = first.fields().to_vec();
        let same = |v: &Value| {
            v.as_struct()
                .is_some_and(|s| s.dims() == [1, 1] && s.fields() == fields.as_slice())
        };
        if items.iter().all(same) {
            let n = items.len();
            let values = items
                .into_iter()
                .flat_map(|v| match v {
                    Value::Struct(s) => s.values,
                    _ => unreachable!(),
                })
                .collect();
            return Ok(Struct::array(vec![1, n], fields, values)?.into());
        }
    }
    Ok(Cell::row(items).into())
}

// ---------------------------------------------------------------------------
// Serializer

struct ValueSerializer;

impl ser::Serializer for ValueSerializer {
    type Ok = Value;
    type Error = Error;
    type SerializeSeq = SeqSerializer;
    type SerializeTuple = SeqSerializer;
    type SerializeTupleStruct = SeqSerializer;
    type SerializeTupleVariant = VariantSeqSerializer;
    type SerializeMap = MapSerializer;
    type SerializeStruct = MapSerializer;
    type SerializeStructVariant = VariantMapSerializer;

    fn serialize_bool(self, v: bool) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_i8(self, v: i8) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_i16(self, v: i16) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_i32(self, v: i32) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_i64(self, v: i64) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_u8(self, v: u8) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_u16(self, v: u16) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_u32(self, v: u32) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_u64(self, v: u64) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_f32(self, v: f32) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_f64(self, v: f64) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_char(self, v: char) -> Result<Value> {
        Ok(Char::new(v.encode_utf8(&mut [0; 4])).into())
    }
    fn serialize_str(self, v: &str) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Value> {
        Ok(v.into())
    }
    fn serialize_none(self) -> Result<Value> {
        Ok(empty())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Value> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Value> {
        Ok(empty())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Value> {
        Ok(empty())
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Value> {
        Ok(variant.into())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Value> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Value> {
        single_field(variant, to_value(value)?)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<SeqSerializer> {
        Ok(SeqSerializer(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> Result<SeqSerializer> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<SeqSerializer> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantSeqSerializer> {
        Ok(VariantSeqSerializer {
            variant,
            items: Vec::with_capacity(len),
        })
    }
    fn serialize_map(self, len: Option<usize>) -> Result<MapSerializer> {
        Ok(MapSerializer {
            fields: Vec::with_capacity(len.unwrap_or(0)),
            key: None,
        })
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<MapSerializer> {
        self.serialize_map(Some(len))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantMapSerializer> {
        Ok(VariantMapSerializer {
            variant,
            fields: Vec::with_capacity(len),
        })
    }
}

struct SeqSerializer(Vec<Value>);

impl ser::SerializeSeq for SeqSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.0.push(to_value(value)?);
        Ok(())
    }
    fn end(self) -> Result<Value> {
        seq_value(self.0)
    }
}
impl ser::SerializeTuple for SeqSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Value> {
        ser::SerializeSeq::end(self)
    }
}
impl ser::SerializeTupleStruct for SeqSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Value> {
        ser::SerializeSeq::end(self)
    }
}

struct VariantSeqSerializer {
    variant: &'static str,
    items: Vec<Value>,
}

impl ser::SerializeTupleVariant for VariantSeqSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.items.push(to_value(value)?);
        Ok(())
    }
    fn end(self) -> Result<Value> {
        single_field(self.variant, seq_value(self.items)?)
    }
}

struct MapSerializer {
    fields: Vec<(String, Value)>,
    key: Option<String>,
}

impl ser::SerializeMap for MapSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<()> {
        let key = to_value(key)?;
        let name = key
            .as_char()
            .ok_or_else(|| {
                Error::Serde(format!("map keys must be strings, found {}", key.class()))
            })?
            .to_row_string()?;
        self.key = Some(name);
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let key = self
            .key
            .take()
            .ok_or_else(|| Error::Serde("map value without a key".into()))?;
        self.fields.push((key, to_value(value)?));
        Ok(())
    }
    fn end(self) -> Result<Value> {
        Ok(Struct::from_fields(self.fields)?.into())
    }
}
impl ser::SerializeStruct for MapSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<()> {
        self.fields.push((key.into(), to_value(value)?));
        Ok(())
    }
    fn end(self) -> Result<Value> {
        ser::SerializeMap::end(self)
    }
}

struct VariantMapSerializer {
    variant: &'static str,
    fields: Vec<(String, Value)>,
}

impl ser::SerializeStructVariant for VariantMapSerializer {
    type Ok = Value;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<()> {
        self.fields.push((key.into(), to_value(value)?));
        Ok(())
    }
    fn end(self) -> Result<Value> {
        single_field(self.variant, Struct::from_fields(self.fields)?.into())
    }
}

// ---------------------------------------------------------------------------
// Deserializer

/// A real numeric scalar
enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    fn into_int<T: TryFrom<i128>>(self, target: &str) -> Result<T> {
        let i = match self {
            Num::Int(i) => i,
            // exact integers only; `as` saturates, the range check catches it
            Num::Float(f) if f.fract() == 0. && f.abs() < 2f64.powi(127) => f as i128,
            Num::Float(f) => {
                return Err(Error::Serde(format!(
                    "{f} is not exactly representable as {target}"
                )));
            }
        };
        T::try_from(i).map_err(|_| Error::Serde(format!("{i} is out of range for {target}")))
    }
    fn into_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }
}

impl Value {
    fn scalar_num(&self, target: &str) -> Result<Num> {
        let n = match self {
            Value::DateTime(t) => return Value::from_datetime(t.clone()).scalar_num(target),
            Value::Numeric(n) if !n.is_complex() => n,
            v => return Err(mismatch(target, v)),
        };
        if n.real().len() != 1 {
            return Err(Error::Scalar(n.real().len()));
        }
        Ok(match n.real() {
            Data::Double(x) => Num::Float(x[0]),
            Data::Single(x) => Num::Float(x[0] as f64),
            Data::Int8(x) => Num::Int(x[0] as i128),
            Data::UInt8(x) => Num::Int(x[0] as i128),
            Data::Int16(x) => Num::Int(x[0] as i128),
            Data::UInt16(x) => Num::Int(x[0] as i128),
            Data::Int32(x) => Num::Int(x[0] as i128),
            Data::UInt32(x) => Num::Int(x[0] as i128),
            Data::Int64(x) => Num::Int(x[0] as i128),
            Data::UInt64(x) => Num::Int(x[0] as i128),
        })
    }
}

impl Value {
    /// A datetime array as its milliseconds since 1970, for deserializing
    fn from_datetime(t: DateTime) -> Value {
        let millis = match t.fraction {
            Some(f) => t.millis.iter().zip(f).map(|(m, f)| m + f).collect(),
            None => t.millis,
        };
        Value::Numeric(Numeric {
            dims: t.dims,
            real: Data::Double(millis),
            imag: None,
            logical: false,
        })
    }
}

/// Splits a numeric array into 1x1 arrays, column-major
fn numeric_elements(n: Numeric) -> Vec<Value> {
    let logical = n.logical;
    macro_rules! split {
        ($($v:ident),+) => {
            match n.real {
                $(Data::$v(x) => x
                    .into_iter()
                    .map(|e| {
                        Value::Numeric(Numeric {
                            dims: vec![1, 1],
                            real: Data::$v(vec![e]),
                            imag: None,
                            logical,
                        })
                    })
                    .collect(),)+
            }
        };
    }
    split!(
        Double, Single, Int8, UInt8, Int16, UInt16, Int32, UInt32, Int64, UInt64
    )
}

/// Splits a struct array into 1x1 structs, column-major
fn struct_elements(s: Struct) -> Vec<Value> {
    let nf = s.fields.len();
    if nf == 0 {
        return (0..s.len())
            .map(|_| Struct::array(vec![1, 1], vec![], vec![]).unwrap().into())
            .collect();
    }
    let mut values = s.values.into_iter();
    (0..s.dims.iter().product::<usize>())
        .map(|_| {
            Value::Struct(Struct {
                dims: vec![1, 1],
                fields: s.fields.clone(),
                values: values.by_ref().take(nf).collect(),
            })
        })
        .collect()
}

/// Elements of an array, for deserializing it as a sequence
fn elements(value: Value) -> Result<Vec<Value>> {
    match value {
        Value::Numeric(n) if n.is_complex() => {
            Err(Error::Unsupported("deserializing complex arrays".into()))
        }
        Value::Numeric(n) => Ok(numeric_elements(n)),
        Value::Char(c) => Ok(c.rows()?.into_iter().map(Value::from).collect()),
        Value::Cell(c) => Ok(c.cells),
        Value::Struct(s) => Ok(struct_elements(s)),
        Value::Sparse(s) if s.is_complex() => {
            Err(Error::Unsupported("deserializing complex arrays".into()))
        }
        // dense column-major values
        Value::Sparse(s) => {
            let logical = s.is_logical();
            Ok(s.to_dense()
                .into_iter()
                .map(|x| {
                    if logical {
                        Value::from(x != 0.)
                    } else {
                        Value::from(x)
                    }
                })
                .collect())
        }
        Value::String(s) => Ok(s
            .strings
            .into_iter()
            .map(|s| {
                Value::String(StringArray {
                    dims: vec![1, 1],
                    strings: vec![s],
                })
            })
            .collect()),
        Value::Table(t) => table_rows(t),
        Value::DateTime(t) => elements(Value::from_datetime(t)),
        v @ Value::Unsupported { .. } => Err(mismatch("an array", &v)),
    }
}

/// Row `i` of a table column with `nrows` rows
fn column_row(column: &Value, i: usize, nrows: usize) -> Result<Value> {
    let width = column.len() / nrows.max(1);
    // the elements of row i, column-major: i, i + nrows, ...
    let pick = |n: usize| (0..width).map(move |j| i + j * n);
    Ok(match column {
        Value::Numeric(n) => {
            let take = |d: &Data| -> Data {
                macro_rules! rows {
                    ($($v:ident),+) => {
                        match d { $(Data::$v(x) => Data::$v(pick(nrows).map(|k| x[k]).collect()),)+ }
                    };
                }
                rows!(
                    Double, Single, Int8, UInt8, Int16, UInt16, Int32, UInt32, Int64, UInt64
                )
            };
            Value::Numeric(Numeric {
                dims: vec![1, width],
                real: take(&n.real),
                imag: n.imag.as_ref().map(take),
                logical: n.logical,
            })
        }
        Value::Char(c) => Value::Char(Char {
            dims: vec![1, width],
            chars: pick(nrows).map(|k| c.chars[k]).collect(),
        }),
        Value::Cell(c) if width == 1 => c.cells[i].clone(),
        Value::Cell(c) => Value::Cell(Cell {
            dims: vec![1, width],
            cells: pick(nrows).map(|k| c.cells[k].clone()).collect(),
        }),
        Value::String(s) => Value::String(StringArray {
            dims: vec![1, width],
            strings: pick(nrows).map(|k| s.strings[k].clone()).collect(),
        }),
        Value::DateTime(t) => Value::DateTime(DateTime {
            dims: vec![1, width],
            millis: pick(nrows).map(|k| t.millis[k]).collect(),
            fraction: t
                .fraction
                .as_ref()
                .map(|f| pick(nrows).map(|k| f[k]).collect()),
            time_zone: t.time_zone.clone(),
            format: t.format.clone(),
        }),
        v => {
            return Err(Error::Unsupported(format!(
                "deserializing table rows of {}",
                v.class()
            )));
        }
    })
}

/// The rows of a table, as 1x1 structs
fn table_rows(t: Table) -> Result<Vec<Value>> {
    let nrows = t.nrows();
    (0..nrows)
        .map(|i| {
            let values = t
                .columns
                .iter()
                .map(|c| column_row(c, i, nrows))
                .collect::<Result<Vec<_>>>()?;
            Ok(Value::Struct(Struct {
                dims: vec![1, 1],
                fields: t.names.clone(),
                values,
            }))
        })
        .collect()
}

/// The columns of a table, as a 1x1 struct
fn table_columns(t: Table) -> Struct {
    Struct {
        dims: vec![1, 1],
        fields: t.names,
        values: t.columns,
    }
}

/// A 1x1 `<missing>` string
fn is_missing(v: &Value) -> bool {
    matches!(v, Value::String(s) if s.strings.as_slice() == [None])
}

struct SeqDeserializer(std::vec::IntoIter<Value>);

impl<'de> de::SeqAccess<'de> for SeqDeserializer {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        self.0.next().map(|v| seed.deserialize(v)).transpose()
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

struct MapDeserializer {
    entries: std::iter::Zip<std::vec::IntoIter<String>, std::vec::IntoIter<Value>>,
    value: Option<Value>,
}

impl MapDeserializer {
    fn new(s: Struct) -> Self {
        Self {
            entries: s.fields.into_iter().zip(s.values),
            value: None,
        }
    }
}

impl<'de> de::MapAccess<'de> for MapDeserializer {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        match self.entries.next() {
            Some((key, value)) => {
                self.value = Some(value);
                seed.deserialize(key.into_deserializer()).map(Some)
            }
            None => Ok(None),
        }
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        let value = self
            .value
            .take()
            .ok_or_else(|| Error::Serde("struct value requested before its field".into()))?;
        seed.deserialize(value)
    }
}

struct EnumDeserializer {
    variant: String,
    value: Value,
}

impl<'de> de::EnumAccess<'de> for EnumDeserializer {
    type Error = Error;
    type Variant = VariantDeserializer;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant)> {
        let variant = seed.deserialize(IntoDeserializer::<'de, Error>::into_deserializer(
            self.variant,
        ))?;
        Ok((variant, VariantDeserializer(self.value)))
    }
}

struct VariantDeserializer(Value);

impl<'de> de::VariantAccess<'de> for VariantDeserializer {
    type Error = Error;
    fn unit_variant(self) -> Result<()> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        seed.deserialize(self.0)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        de::Deserializer::deserialize_seq(self.0, visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        de::Deserializer::deserialize_map(self.0, visitor)
    }
}

macro_rules! deserialize_int {
    ($($method:ident => $t:ty, $visit:ident;)+) => {
        $(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
            let target = stringify!($t);
            visitor.$visit(self.scalar_num(target)?.into_int::<$t>(target)?)
        }
        )+
    };
}

impl<'de> de::Deserializer<'de> for Value {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self {
            Value::Numeric(ref n) if n.is_complex() => {
                Err(Error::Unsupported("deserializing complex arrays".into()))
            }
            Value::Numeric(ref n) if n.real().is_empty() => visitor.visit_unit(),
            Value::Numeric(ref n) if n.real().len() == 1 => match n.real() {
                Data::UInt8(x) if n.is_logical() => visitor.visit_bool(x[0] != 0),
                Data::Double(x) => visitor.visit_f64(x[0]),
                Data::Single(x) => visitor.visit_f32(x[0]),
                Data::Int8(x) => visitor.visit_i8(x[0]),
                Data::UInt8(x) => visitor.visit_u8(x[0]),
                Data::Int16(x) => visitor.visit_i16(x[0]),
                Data::UInt16(x) => visitor.visit_u16(x[0]),
                Data::Int32(x) => visitor.visit_i32(x[0]),
                Data::UInt32(x) => visitor.visit_u32(x[0]),
                Data::Int64(x) => visitor.visit_i64(x[0]),
                Data::UInt64(x) => visitor.visit_u64(x[0]),
            },
            Value::Char(ref c) if c.to_row_string().is_ok() => {
                visitor.visit_string(c.to_row_string()?)
            }
            Value::String(ref s) if s.strings.len() == 1 => match &s.strings[0] {
                Some(s) => visitor.visit_string(s.clone()),
                None => visitor.visit_unit(),
            },
            Value::Struct(s) if s.len() == 1 => visitor.visit_map(MapDeserializer::new(s)),
            Value::Table(t) => visitor.visit_map(MapDeserializer::new(table_columns(t))),
            Value::DateTime(t) => Value::from_datetime(t).deserialize_any(visitor),
            v => visitor.visit_seq(SeqDeserializer(elements(v)?.into_iter())),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let b = match self.scalar_num("bool")? {
            Num::Int(i) => i != 0,
            Num::Float(f) => f != 0.,
        };
        visitor.visit_bool(b)
    }

    deserialize_int! {
        deserialize_i8 => i8, visit_i8;
        deserialize_i16 => i16, visit_i16;
        deserialize_i32 => i32, visit_i32;
        deserialize_i64 => i64, visit_i64;
        deserialize_u8 => u8, visit_u8;
        deserialize_u16 => u16, visit_u16;
        deserialize_u32 => u32, visit_u32;
        deserialize_u64 => u64, visit_u64;
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_f32(self.scalar_num("f32")?.into_f64() as f32)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_f64(self.scalar_num("f64")?.into_f64())
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let s = String::try_from(&self)?;
        let mut chars = s.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => visitor.visit_char(c),
            _ => Err(Error::Serde(format!(
                "expected a single character, found {s:?}"
            ))),
        }
    }
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_string(visitor)
    }
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_string(String::try_from(&self)?)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_byte_buf(visitor)
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self {
            Value::Numeric(Numeric {
                real: Data::UInt8(x),
                imag: None,
                ..
            }) => visitor.visit_byte_buf(x),
            v => v.deserialize_seq(visitor),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        if is_empty_numeric(&self) || is_missing(&self) {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        if is_empty_numeric(&self) {
            visitor.visit_unit()
        } else {
            Err(mismatch("[]", &self))
        }
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        self.deserialize_unit(visitor)
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_seq(SeqDeserializer(elements(self)?.into_iter()))
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self {
            Value::Struct(s) if s.len() == 1 => visitor.visit_map(MapDeserializer::new(s)),
            Value::Table(t) => visitor.visit_map(MapDeserializer::new(table_columns(t))),
            Value::Struct(s) => Err(Error::Scalar(s.len())),
            v => Err(mismatch("struct", &v)),
        }
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        match self {
            // unit variant
            Value::Char(c) => visitor.visit_enum(c.to_row_string()?.into_deserializer()),
            v @ Value::String(_) => visitor.visit_enum(String::try_from(&v)?.into_deserializer()),
            // {Variant: data}
            Value::Struct(s) if s.len() == 1 && s.fields.len() == 1 => {
                let (variant, value) = s.fields.into_iter().zip(s.values).next().unwrap();
                visitor.visit_enum(EnumDeserializer { variant, value })
            }
            v => Err(mismatch("char or 1x1 struct with one field (enum)", &v)),
        }
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_string(visitor)
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_unit()
    }
}
