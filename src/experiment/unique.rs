//! Maps read back from saved evidence. JSON readers disagree about which
//! value of a repeated key counts, and an ordinary map silently keeps the
//! last. Refuse the repeat so that every reader sees the same facts.

use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

struct Unique<V>(BTreeMap<String, V>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Unique<V> {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_map(Entries(PhantomData))
    }
}

struct Entries<V>(PhantomData<V>);

impl<'de, V: Deserialize<'de>> Visitor<'de> for Entries<V> {
    type Value = Unique<V>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map without repeated keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = BTreeMap::new();

        // Compare decoded keys. Two spellings can name the same one.
        while let Some(key) = map.next_key()? {
            let Entry::Vacant(entry) = entries.entry(key) else {
                // The key is untrusted text. The parser adds its position.
                return Err(A::Error::custom("repeated key in saved evidence"));
            };
            entry.insert(map.next_value()?);
        }

        Ok(Unique(entries))
    }
}

pub(super) fn map<'de, D, V>(de: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    Unique::deserialize(de).map(|entries| entries.0)
}

pub(super) fn nested<'de, D, V>(de: D) -> Result<BTreeMap<String, BTreeMap<String, V>>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    let rows: BTreeMap<String, Unique<V>> = map(de)?;
    Ok(rows.into_iter().map(|(id, row)| (id, row.0)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Result<BTreeMap<String, BTreeMap<String, u8>>, serde_json::Error> {
        nested(&mut serde_json::Deserializer::from_str(json))
    }

    #[test]
    fn a_key_can_appear_once_per_map_however_it_is_spelled() {
        // The same name in two different rows is not a repeat.
        let rows = read(r#"{"b":{"x":1,"y":2},"a":{"x":3}}"#).unwrap();
        assert_eq!(
            rows["b"],
            BTreeMap::from([("x".into(), 1), ("y".into(), 2)])
        );
        assert_eq!(rows["a"]["x"], 3);
        assert!(read("{}").unwrap().is_empty());

        for repeated in [
            r#"{"a":{"x":1,"x":2}}"#,
            r#"{"a":{"x":1,"x":1}}"#,
            r#"{"a":{"x":1,"\u0078":2}}"#,
            r#"{"a":{"x":1},"b":{},"a":{"x":1}}"#,
            r#"{"\u0061":{},"a":{}}"#,
        ] {
            let error = read(repeated).unwrap_err().to_string();
            assert!(
                error.contains("repeated key") && error.contains("line 1"),
                "{repeated}: {error}"
            );
        }
    }
}
