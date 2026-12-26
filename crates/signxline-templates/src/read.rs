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
        path: String::new(),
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
    path: String,
    depth: u8,
}

impl Reader<'_> {
    fn next(&mut self, path: String) -> Reader<'_> {
        Reader {
            errors: self.errors,
            diagnostics: self.diagnostics,
            nodes: self.nodes,
            path,
            depth: self.depth + 1,
        }
    }

    fn check<E: Error>(&mut self) -> Result<(), E> {
        if self.depth >= 32 {
            self.errors
                .add(&self.path, Code::Limit, "JSON nesting exceeds 32 levels.");
            return Err(E::custom("depth"));
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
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
        Ok(x.into())
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut a: A) -> Result<Value, A::Error> {
        self.check()?;
        if self.path == "/body"
            || self
                .path
                .rsplit_once('/')
                .is_some_and(|(p, _)| p.ends_with("/content"))
        {
            *self.nodes += 1;
            if *self.nodes > 20000 {
                self.errors.add(
                    &self.path,
                    Code::Limit,
                    "The document exceeds 20,000 nodes.",
                );
                return Err(A::Error::custom("nodes"));
            }
        }
        self.diagnostics.record(&self.path);
        let mut m = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            let p = child(&self.path, &k);
            if m.contains_key(&k) {
                self.errors
                    .add(&p, Code::Duplicate, "This key appears twice.");
                return Err(A::Error::custom("duplicate"));
            }
            // No field name in v1 exceeds 64 bytes. Avoid copying a huge
            // unknown name into every descendant pointer.
            if k.len() > 64 {
                self.errors
                    .add(&p, Code::Unknown, "This field is not allowed here.");
                return Err(A::Error::custom("unknown field"));
            }
            self.diagnostics.record(&p);
            m.insert(k, a.next_value_seed(self.next(p))?);
        }
        Ok(Value::Object(m))
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut a: A) -> Result<Value, A::Error> {
        self.check()?;
        let mut v = vec![];
        while let Some(x) = a.next_element_seed(self.next(format!("{}/{}", self.path, v.len())))? {
            v.push(x)
        }
        Ok(Value::Array(v))
    }
}
