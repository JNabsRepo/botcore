use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
pub const LIMIT: usize = 1024 * 1024;
pub(crate) const MAX_INTEGER: u64 = (1 << 53) - 1;

// Validate during decoding. A map built first by serde_json::from_slice::<Value>
// would already have lost duplicate keys and could hide a different intent.
struct Strict(Value);
struct JsonVisitor;
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(JsonVisitor)
    }
}
impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Strict;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "JSON with unique keys and exact safe integers")
    }
    fn visit_bool<E: de::Error>(self, x: bool) -> Result<Strict, E> {
        Ok(Strict(Value::Bool(x)))
    }
    fn visit_str<E: de::Error>(self, x: &str) -> Result<Strict, E> {
        Ok(Strict(Value::String(x.into())))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Strict, E> {
        Ok(Strict(Value::Null))
    }
    fn visit_u64<E: de::Error>(self, x: u64) -> Result<Strict, E> {
        if x > MAX_INTEGER {
            return Err(E::custom("unsafe integer"));
        }
        Ok(Strict(Value::from(x)))
    }
    fn visit_i64<E: de::Error>(self, x: i64) -> Result<Strict, E> {
        if x.unsigned_abs() > MAX_INTEGER {
            return Err(E::custom("unsafe integer"));
        }
        Ok(Strict(Value::from(x)))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strict, A::Error> {
        let mut v = Vec::new();
        while let Some(Strict(x)) = seq.next_element()? {
            v.push(x)
        }
        Ok(Strict(Value::Array(v)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strict, A::Error> {
        let mut v = Map::new();
        while let Some(k) = map.next_key::<String>()? {
            if v.contains_key(&k) {
                return Err(de::Error::custom("duplicate key"));
            }
            v.insert(k, map.next_value::<Strict>()?.0);
        }
        Ok(Strict(Value::Object(v)))
    }
}
pub(crate) fn depth_ok(v: &Value, left: u8) -> bool {
    match v {
        Value::Array(a) => left > 0 && a.iter().all(|row| depth_ok(row, left - 1)),
        Value::Object(m) => left > 0 && m.values().all(|row| depth_ok(row, left - 1)),
        _ => true,
    }
}
pub fn parse(raw: &[u8]) -> Result<Value, String> {
    if raw.len() > LIMIT {
        return Err("TOO_LARGE".into());
    }
    let Strict(value) = serde_json::from_slice(raw).map_err(|_| "MALFORMED")?;
    if !depth_ok(&value, 32) {
        return Err("DEPTH".into());
    }
    Ok(value)
}

/// Why `parse` refused these bytes, when the decoder can tell: a cause and the
/// position (line, column). Never the refused text itself, which can hold a
/// malformed identity. The error code stays MALFORMED (ruling R16).
pub fn cause(raw: &[u8]) -> Option<(&'static str, usize, usize)> {
    if raw.len() > LIMIT {
        return None;
    }
    let e = serde_json::from_slice::<Strict>(raw).err()?;
    let text = e.to_string();
    let kind = if text.starts_with("duplicate key") {
        "duplicate-key"
    } else if text.starts_with("unsafe integer") {
        "unsafe-integer"
    } else if text.contains("floating point") || text.starts_with("number out of range") {
        "number-form"
    } else if e.is_eof() {
        "truncated"
    } else {
        "syntax"
    };
    Some((kind, e.line(), e.column()))
}
