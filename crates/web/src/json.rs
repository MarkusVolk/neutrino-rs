//! JSON as the interfaces of the box take and give it. Objects come out sorted by name and without spaces, as the old
//! program writes them.

use serde::de::{Deserialize, DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;
use std::io::{ErrorKind, Result};
use std::path::Path;

/// Parses a text, but not one where an object has a name twice: two readers could see two different things in it.
pub fn parse(text: &[u8]) -> Option<Value> {
    let mut parser = serde_json::Deserializer::from_slice(text);
    let value = Strict.deserialize(&mut parser).ok()?;
    parser.end().ok().map(|()| value)
}

struct Strict;

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> std::result::Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, v: bool) -> std::result::Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E>(self, v: i64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E>(self, v: f64) -> std::result::Result<Value, E> {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, v: &str) -> std::result::Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(value) = seq.next_element_seed(Strict)? {
            list.push(value);
        }
        Ok(Value::Array(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> std::result::Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some(name) = access.next_key::<String>()? {
            let value = access.next_value_seed(Strict)?;
            if map.insert(name, value).is_some() {
                return Err(A::Error::custom("a name comes twice"));
            }
        }
        Ok(Value::Object(map))
    }
}

/// A whole number, also one that is written with a point.
pub fn whole(value: &Value) -> Option<i64> {
    let from_float = |v: f64| (v.fract() == 0.0 && v.abs() < 9e18).then_some(v as i64);
    value.as_i64().or_else(|| if value.is_u64() { None } else { value.as_f64().and_then(from_float) })
}

/// The text of a member; numbers and booleans as they are written, empty for all others.
pub fn text(object: &Value, name: &str) -> String {
    match &object[name] {
        Value::String(text) => text.clone(),
        value @ (Value::Number(_) | Value::Bool(_)) => value.to_string(),
        _ => String::new(),
    }
}

/// Reads the object of a file, an empty one without the file. One that cannot be read is set aside, not lost.
pub fn load(path: &Path) -> Map<String, Value> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return Map::new(),
    };
    if let Ok(Value::Object(map)) = Value::deserialize(&mut serde_json::Deserializer::from_slice(&bytes)) {
        return map;
    }
    let mut aside = path.as_os_str().to_owned();
    aside.push(".broken");
    let _ = nn_config::write(Path::new(&aside), &bytes, 0o600);
    Map::new()
}

/// Writes a file only the program itself may read.
pub fn save(path: &Path, text: &[u8]) -> Result<()> {
    match nn_config::write(path, text, 0o600) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            std::fs::create_dir_all(path.parent().unwrap_or(path))?;
            nn_config::write(path, text, 0o600)
        }
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strict() {
        assert_eq!(parse(br#" {"b":[1,2.5,null],"a":{"x":true}} "#), Some(json!({"a":{"x":true},"b":[1,2.5,null]})));
        for bad in [r#"{"a":1,"a":1}"#, r#"{"a":{"b":1,"b":2}}"#, "{} x", "", "{", "{\"a\":1,}", "// x\n{}"] {
            assert_eq!(parse(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(parse(b"\"\xff\""), None);
        assert_eq!(parse("[".repeat(100_000).as_bytes()), None);
    }

    #[test]
    fn numbers() {
        assert_eq!([json!(3), json!(-3.0), json!(1e3)].map(|v| whole(&v)), [Some(3), Some(-3), Some(1000)]);
        assert_eq!([json!(3.5), json!("3"), json!(u64::MAX), json!(1e300)].map(|v| whole(&v)), [None; 4]);
        let object = json!({"a": "x", "b": 5, "c": [1]});
        assert_eq!(["a", "b", "c", "d"].map(|name| text(&object, name)), ["x", "5", "", ""]);
    }
}
