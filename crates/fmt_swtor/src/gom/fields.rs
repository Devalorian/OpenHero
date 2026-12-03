//! An object's field values, decoded. Worked out from real buckets and
//! checked two ways: 1,289 of 1,291 objects in a bucket decode to exactly
//! their last byte, and every field the schema defines (13,220 of them)
//! has the type the schema gives it.
//!
//! **Numbers** are variable length. A byte below `0xc0` is its own value.
//! `0xc8`+k is followed by k+1 bytes of a big-endian number; `0xc0`+k by
//! k+1 bytes of its negative.
//!
//! **The stream** (decompressed): zero padding to an 8-byte boundary,
//! counting from where the data sits in its record; then as many raw
//! little-endian u64 ids as the record says (its u16 at +36); then the
//! object's class value, its field count, and the fields.
//!
//! **A field** is its id, as the difference from the previous field's id
//! (the first from 0), a type byte, and a value:
//!
//! | type | value |
//! |---|---|
//! | 1 | a reference to another object, by id |
//! | 2 | integer |
//! | 3 | boolean (one byte) |
//! | 4 | float (4 bytes, little-endian) |
//! | 5 | enum value |
//! | 6 | string: length, bytes |
//! | 7 | list: element type, count, count again, then per item an index and the value |
//! | 8 | map: key type, value type, count, count again, then per entry the key (string keys after a prefix byte) and value |
//! | 9 | embedded object: a marker byte, then a field count and fields |
//! | 0x0f | another kind of object reference, by id |
//! | 0x12 | three floats (12 bytes, little-endian) |
//! | 0x14 | a time or duration [verify: unit] |

use super::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Ref(u64),
    Int(i64),
    Bool(bool),
    Float(f32),
    Enum(i64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Object(Vec<Field>),
    Ref2(u64),
    Vec3([f32; 3]),
    Time(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: u64,
    /// The type byte as stored, to check against the schema.
    pub kind: u8,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fields {
    /// Ids carried in the header (meaning not yet known).
    pub header_ids: Vec<u64>,
    /// A per-class value: the same for every object of a kind.
    pub class: i64,
    pub fields: Vec<Field>,
}

struct R<'a> {
    b: &'a [u8],
    at: usize,
}

impl R<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let x = *self.b.get(self.at).ok_or(Error::Short { at: self.at })?;
        self.at += 1;
        Ok(x)
    }

    fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        let s = self
            .b
            .get(self.at..self.at + n)
            .ok_or(Error::Short { at: self.at })?;
        self.at += n;
        Ok(s)
    }

    /// A number: (negative, magnitude). Magnitudes reach 64 bits (ids).
    fn number(&mut self) -> Result<(bool, u64), Error> {
        let at = self.at;
        let lead = self.byte()?;
        let (neg, len) = match lead {
            0..=0xbf => return Ok((false, lead as u64)),
            0xc0..=0xc7 => (true, (lead - 0xbf) as usize),
            0xc8..=0xcf => (false, (lead - 0xc7) as usize),
            0xd0 => return Ok((false, 0)),
            _ => {
                return Err(Error::Value {
                    at,
                    what: format!("number lead {lead:#x}"),
                });
            }
        };
        let bytes = self.take(len)?;
        Ok((neg, bytes.iter().fold(0u64, |n, b| n << 8 | *b as u64)))
    }

    fn unsigned(&mut self) -> Result<u64, Error> {
        Ok(self.number()?.1)
    }

    fn signed(&mut self) -> Result<i64, Error> {
        let (neg, m) = self.number()?;
        let v = m as i64;
        Ok(if neg { v.wrapping_neg() } else { v })
    }

    fn count(&mut self) -> Result<usize, Error> {
        let n = self.unsigned()? as usize;
        if n > self.b.len() {
            return Err(Error::Value {
                at: self.at,
                what: format!("count {n}"),
            });
        }
        Ok(n)
    }

    fn value(&mut self, kind: u8) -> Result<Value, Error> {
        Ok(match kind {
            1 => Value::Ref(self.unsigned()?),
            2 => Value::Int(self.signed()?),
            3 => Value::Bool(self.byte()? != 0),
            4 => Value::Float(f32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            5 => Value::Enum(self.signed()?),
            6 => {
                let n = self.count()?;
                Value::Str(String::from_utf8_lossy(self.take(n)?).into_owned())
            }
            7 => {
                let element = self.byte()?;
                let n = self.count()?;
                let _again = self.count()?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    let _index = self.unsigned()?;
                    items.push(self.value(element)?);
                }
                Value::List(items)
            }
            8 => {
                let (key, value) = (self.byte()?, self.byte()?);
                let n = self.count()?;
                let _again = self.count()?;
                let mut entries = Vec::with_capacity(n);
                for _ in 0..n {
                    if key == 6 {
                        let _prefix = self.byte()?;
                    }
                    entries.push((self.value(key)?, self.value(value)?));
                }
                Value::Map(entries)
            }
            9 | 0x18 => {
                let _marker = self.byte()?;
                Value::Object(self.fields()?)
            }
            0x0f => Value::Ref2(self.unsigned()?),
            0x12 => {
                let f = self.take(12)?;
                let x = |i: usize| f32::from_le_bytes(f[i..i + 4].try_into().unwrap());
                Value::Vec3([x(0), x(4), x(8)])
            }
            0x14 | 0x15 => Value::Time(self.signed()?),
            other => {
                return Err(Error::Value {
                    at: self.at - 1,
                    what: format!("field type {other:#x}"),
                });
            }
        })
    }

    fn fields(&mut self) -> Result<Vec<Field>, Error> {
        let n = self.count()?;
        let mut id = 0u64;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            id = id.wrapping_add(self.unsigned()?);
            let kind = self.byte()?;
            let value = self.value(kind)?;
            out.push(Field { id, kind, value });
        }
        Ok(out)
    }
}

/// A short sketch of a field tree, for a probe showing what a reader did not
/// recognise: field ids, value shapes and small values, nested a few levels
/// deep and cut off after a few fields a level.
pub fn sketch(fields: &[Field]) -> String {
    fn short(value: &Value) -> String {
        match value {
            Value::Str(s) if s.len() > 40 => format!("{:?}...", &s[..s.floor_char_boundary(40)]),
            Value::List(items) => format!("list of {}", items.len()),
            Value::Map(entries) => format!("map of {}", entries.len()),
            Value::Ref(x) | Value::Ref2(x) => format!("ref {x:016x}"),
            other => format!("{other:?}"),
        }
    }

    fn write(fields: &[Field], depth: usize, out: &mut String) {
        if depth > 4 {
            return;
        }
        let pad = "  ".repeat(depth);
        for field in fields.iter().take(8) {
            match &field.value {
                Value::Object(inner) => {
                    out.push_str(&format!(
                        "{pad}{:016x} object ({} fields)\n",
                        field.id,
                        inner.len()
                    ));
                    write(inner, depth + 1, out);
                }
                Value::Map(entries) => {
                    let shown: Vec<String> = entries
                        .iter()
                        .take(6)
                        .map(|(key, value)| format!("{} -> {}", short(key), short(value)))
                        .collect();
                    out.push_str(&format!(
                        "{pad}{:016x} map of {}: {}\n",
                        field.id,
                        entries.len(),
                        shown.join(", ")
                    ));
                    if depth < 3 {
                        for (_, value) in entries.iter().take(3) {
                            if let Value::Object(inner) = value {
                                write(inner, depth + 1, out);
                            }
                        }
                    }
                }
                other => {
                    out.push_str(&format!("{pad}{:016x} {}\n", field.id, short(other)));
                }
            }
        }
    }

    let mut out = String::new();
    write(fields, 0, &mut out);
    out
}

/// Decodes a stream: `data_at` is where the stream's bytes sit in their
/// record (for the padding), `header_ids` how many ids its header carries.
pub fn decode(stream: &[u8], data_at: usize, header_ids: usize) -> Result<Fields, Error> {
    let mut r = R {
        b: stream,
        at: (8 - data_at % 8) % 8,
    };
    let mut ids = Vec::with_capacity(header_ids);
    for _ in 0..header_ids {
        ids.push(u64::from_le_bytes(r.take(8)?.try_into().unwrap()));
    }
    if r.at >= stream.len() {
        return Ok(Fields {
            header_ids: ids,
            class: 0,
            fields: Vec::new(),
        });
    }
    let class = r.signed()?;
    let fields = r.fields()?;
    if r.at != stream.len() {
        return Err(Error::Value {
            at: r.at,
            what: format!("{} bytes left over", stream.len() - r.at),
        });
    }
    Ok(Fields {
        header_ids: ids,
        class,
        fields,
    })
}

#[cfg(test)]
mod sketch_tests {
    use super::*;

    #[test]
    fn a_sketch_shows_ids_shapes_and_nesting() {
        let fields = vec![
            Field {
                id: 0x10,
                kind: 4,
                value: Value::Float(1.5),
            },
            Field {
                id: 0x11,
                kind: 9,
                value: Value::Object(vec![Field {
                    id: 0x12,
                    kind: 7,
                    value: Value::List(vec![Value::Int(1)]),
                }]),
            },
            Field {
                id: 0x13,
                kind: 8,
                value: Value::Map(vec![(Value::Str("CAM1".into()), Value::Int(2))]),
            },
        ];
        let text = sketch(&fields);
        assert!(text.contains("0000000000000010 Float(1.5)"), "{text}");
        assert!(
            text.contains("0000000000000011 object (1 fields)"),
            "{text}"
        );
        assert!(text.contains("0000000000000012 list of 1"), "{text}");
        assert!(text.contains("Str(\"CAM1\") -> Int(2)"), "{text}");
    }
}
