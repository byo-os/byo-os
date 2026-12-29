//! Between the TOML files of `byo-settings` and the values that go to other devices, which are JSON.

use std::collections::BTreeMap;

use serde_json::Value as Json;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Value};

/// The keys at the top of a file. Tables are one value, so all in them stays together. What has no form in JSON, such as a date,
/// is left out, and then it stays as it is here.
pub type Values = BTreeMap<String, Json>;

const DEEPEST: usize = 16;

pub fn read(text: &str) -> Option<Values> {
    let document: DocumentMut = text.parse().ok()?;
    let all = document.iter();
    let all = all.filter_map(|(key, item)| Some((key.to_owned(), from_item(item, 0)?)));
    Some(all.collect())
}

fn from_item(item: &Item, depth: usize) -> Option<Json> {
    if depth > DEEPEST {
        return None;
    }
    match item {
        Item::None => None,
        Item::Value(value) => from_value(value, depth),
        Item::Table(table) => {
            let all = table.iter();
            let all = all.map(|(k, i)| Some((k.to_owned(), from_item(i, depth + 1)?)));
            Some(Json::Object(all.collect::<Option<_>>()?))
        }
        Item::ArrayOfTables(tables) => {
            let one = |table: &toml_edit::Table| {
                let all = table.iter();
                let all = all.map(|(k, i)| Some((k.to_owned(), from_item(i, depth + 2)?)));
                Some(Json::Object(all.collect::<Option<_>>()?))
            };
            Some(Json::Array(tables.iter().map(one).collect::<Option<_>>()?))
        }
    }
}

fn from_value(value: &Value, depth: usize) -> Option<Json> {
    if depth > DEEPEST {
        return None;
    }
    Some(match value {
        Value::String(s) => s.value().as_str().into(),
        Value::Integer(i) => (*i.value()).into(),
        Value::Float(f) => serde_json::Number::from_f64(*f.value())?.into(),
        Value::Boolean(b) => (*b.value()).into(),
        Value::Datetime(_) => return None,
        Value::Array(all) => {
            let all = all.iter().map(|v| from_value(v, depth + 1));
            Json::Array(all.collect::<Option<_>>()?)
        }
        Value::InlineTable(table) => {
            let all = table.iter();
            let all = all.map(|(k, v)| Some((k.to_owned(), from_value(v, depth + 1)?)));
            Json::Object(all.collect::<Option<_>>()?)
        }
    })
}

/// `None` if there is something in it that TOML doesn't have.
pub fn to_toml(json: &Json) -> Option<Value> {
    fn convert(json: &Json, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        Some(match json {
            Json::Null => return None,
            Json::Bool(b) => (*b).into(),
            Json::Number(n) => match n.as_i64() {
                Some(i) => i.into(),
                None if n.is_f64() => n.as_f64()?.into(),
                None => return None,
            },
            Json::String(s) => s.as_str().into(),
            Json::Array(all) => {
                let all = all.iter().map(|j| convert(j, depth + 1));
                Value::Array(all.collect::<Option<Array>>()?)
            }
            Json::Object(all) => {
                let mut table = InlineTable::new();
                for (key, value) in all {
                    table.insert(key.as_str(), convert(value, depth + 1)?);
                }
                Value::InlineTable(table)
            }
        })
    }
    convert(json, 0)
}

/// The text of a file with other values, or without them. All else in it stays as it was, also comments.
pub fn change(text: &str, changes: &[(String, Option<Json>)]) -> Option<String> {
    let mut document: DocumentMut = text.parse().ok()?;
    for (key, value) in changes {
        let Some(value) = value else {
            document.remove(key);
            continue;
        };
        let mut value = to_toml(value)?;
        if let Some(old) = document.get_mut(key).and_then(Item::as_value_mut) {
            // Inserting it would drop the comments before the key.
            value.decor_mut().clone_from(old.decor());
            *old = value;
        } else {
            // It may be a table with a heading. A new one goes before all of these.
            document.remove(key);
            document.insert(key, Item::Value(value));
        }
    }
    let new = document.to_string();
    // If this went wrong, nothing is changed rather than something else.
    let (before, after) = (read(text)?, read(&new)?);
    let is_right = changes.iter().all(|(k, v)| after.get(k) == v.as_ref())
        && before
            .iter()
            .all(|(k, v)| changes.iter().any(|c| c.0 == *k) || after.get(k) == Some(v));
    is_right.then_some(new)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TEXT: &str = "# Mine\nsize = 64 # large\nwhen = 2026-01-01\napps = [\"a\", 'b']\nx = 1.5\n\n[edge]\ngap = [1, { a = true }]\n";

    #[test]
    fn there_and_back() {
        let values = read(TEXT).unwrap();
        assert_eq!(values["size"], json!(64));
        assert_eq!(values["apps"], json!(["a", "b"]));
        assert_eq!(values["edge"], json!({ "gap": [1, { "a": true }] }));
        assert!(!values.contains_key("when"));
        for value in values.values() {
            let text = format!("k = {}\n", to_toml(value).unwrap());
            assert_eq!(read(&text).unwrap()["k"], *value, "{text}");
        }
        assert!(to_toml(&json!(null)).is_none() && to_toml(&json!([null])).is_none());
        assert!(to_toml(&json!(u64::MAX)).is_none());
        assert_eq!(read("a = "), None);
    }

    #[test]
    fn the_rest_of_a_file_stays() {
        let changes = [
            ("size".to_owned(), Some(json!(48))),
            ("new".to_owned(), Some(json!("a\n[b]\"c"))),
            ("x".to_owned(), None),
            ("edge".to_owned(), Some(json!({ "gap": 2 }))),
        ];
        let new = change(TEXT, &changes).unwrap();
        assert!(
            new.contains("# Mine\nsize = 48 # large\nwhen = 2026-01-01\n"),
            "{new}"
        );
        assert!(!new.contains("x = 1.5") && !new.contains("[edge]"), "{new}");
        assert_eq!(read(&new).unwrap()["new"], json!("a\n[b]\"c"));
        let none: Vec<_> = read("a = 1\n")
            .unwrap()
            .into_keys()
            .map(|k| (k, None))
            .collect();
        assert_eq!(change("a = 1\n", &none).unwrap().trim(), "");
    }

    #[test]
    fn deep_ones_are_refused() {
        let mut deep = json!(1);
        for _ in 0..100 {
            deep = json!([deep]);
        }
        assert!(to_toml(&deep).is_none());
    }
}
