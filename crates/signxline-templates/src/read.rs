//! Stop at the input limits before building the rest of the JSON tree.
use crate::{Code, Problems, problem::child};
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

pub(crate) fn read(
    bytes: &[u8],
    diagnostics: &mut crate::problem::Diagnostics,
) -> Result<Value, Problems> {
    let mut errors = Problems::default();
    if bytes.len() > 2 * 1024 * 1024 {
        errors.add("", Code::Limit, "The file exceeds 2 MiB.");
        return Err(errors);
    }
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let result = Reader {
        errors: &mut errors,
        diagnostics,
        nodes: &mut 0,
        path: &mut Vec::new(),
        position: 0,
        depth: 0,
    }
    .deserialize(&mut d)
    .and_then(|v| d.end().map(|_| v));
    result.map_err(|_| {
        if errors.first.is_empty() {
            errors.add("", Code::Invalid, "Expected UTF-8 JSON.")
        }
        errors
    })
}

struct Reader<'a> {
    errors: &'a mut Problems,
    diagnostics: &'a mut crate::problem::Diagnostics,
    nodes: &'a mut usize,
    path: &'a mut Vec<String>,
    position: usize,
    depth: u8,
}

impl Reader<'_> {
    fn pointer(&self) -> String {
        self.path
            .iter()
            .fold(String::new(), |p, key| child(&p, key))
    }

    fn next(&mut self, key: String) -> Reader<'_> {
        self.path.push(key);
        Reader {
            errors: self.errors,
            diagnostics: self.diagnostics,
            nodes: self.nodes,
            path: self.path,
            position: self.position,
            depth: self.depth + 1,
        }
    }

    fn check<E: Error>(&mut self) -> Result<(), E> {
        if self.depth >= 32 {
            self.errors.add(
                &self.pointer(),
                Code::Limit,
                "JSON nesting exceeds 32 levels.",
            );
            return Err(E::custom("depth"));
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(mut self, d: D) -> Result<Value, D::Error> {
        if let Some(key) = self.path.last() {
            self.position = self.diagnostics.record(self.position, key);
        }
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_str<E>(self, x: &str) -> Result<Value, E> {
        Ok(x.into())
    }

    fn visit_bool<E>(self, x: bool) -> Result<Value, E> {
        Ok(x.into())
    }

    fn visit_i64<E>(self, x: i64) -> Result<Value, E> {
        Ok(x.into())
    }

    fn visit_u64<E>(self, x: u64) -> Result<Value, E> {
        Ok(x.into())
    }

    fn visit_f64<E>(self, x: f64) -> Result<Value, E> {
        // All v1 integer fields fit in u32, including column weights.
        if x.fract() == 0. && (0.0..=u32::MAX as f64).contains(&x) {
            return Ok((x as u32).into());
        }
        Ok(x.into())
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut a: A) -> Result<Value, A::Error> {
        self.check()?;
        if matches!(self.path.as_slice(), [key] if key == "body")
            || matches!(self.path.as_slice(), [.., key, _] if key == "content")
        {
            *self.nodes += 1;
            if *self.nodes > 20000 {
                self.errors.add(
                    &self.pointer(),
                    Code::Limit,
                    "The document exceeds 20,000 nodes.",
                );
                return Err(A::Error::custom("nodes"));
            }
        }
        let mut m = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if m.contains_key(&k) {
                self.errors.add(
                    &child(&self.pointer(), &k),
                    Code::Duplicate,
                    "This key appears twice.",
                );
                return Err(A::Error::custom("duplicate"));
            }
            // No field name in v1 exceeds 64 bytes.
            if k.len() > 64 {
                self.errors.add(
                    &child(&self.pointer(), &k),
                    Code::Unknown,
                    "This field is not allowed here.",
                );
                return Err(A::Error::custom("unknown field"));
            }
            let value = a.next_value_seed(self.next(k.clone()))?;
            self.path.pop();
            m.insert(k, value);
        }
        Ok(Value::Object(m))
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut a: A) -> Result<Value, A::Error> {
        self.check()?;
        let mut v = vec![];
        loop {
            let next = a.next_element_seed(self.next(v.len().to_string()))?;
            self.path.pop();
            match next {
                Some(x) => v.push(x),
                None => return Ok(Value::Array(v)),
            }
        }
    }
}
