//! Serialize drawing data with the same quoting and parser as BYO pickers.
use byo::{Command, Prop, emitter::Emitter, parser::parse};
use serde_json::{Value, json};

pub fn convert(data: &Value) -> Option<Vec<u8>> {
    if let Some(text) = data.as_str() {
        let mut rows = vec![];
        let mut page = 0;
        for command in parse(text).ok()? {
            let Command::Upsert { kind, props, .. } = command else {
                return None;
            };
            let mut row = json!({"kind":kind.to_string()});
            for prop in props {
                match prop {
                    Prop::Value { key, value } => row[key.as_ref()] = json!(value.to_string()),
                    Prop::Boolean { key } => row[key.as_ref()] = json!("true"),
                    _ => {}
                }
            }
            if kind == "page" {
                page = row["number"].as_str()?.parse::<u32>().ok()?;
            } else {
                row["page"] = json!(page.to_string());
                rows.push(row);
            }
        }
        serde_json::to_vec(&rows).ok()
    } else {
        let page = data["page"].as_u64()?;
        let mut emitter = Emitter::new(vec![]);
        emitter
            .upsert("page", "_", &[Prop::val("number", page.to_string())][..])
            .ok()?;
        for row in data["items"].as_array()? {
            let kind = row["kind"].as_str()?;
            if !kind.bytes().all(|b| b.is_ascii_lowercase()) || kind.is_empty() {
                return None;
            }
            let mut props = vec![];
            for key in ["at", "width", "color", "text"] {
                if let Some(value) = row[key].as_str() {
                    props.push(Prop::val(key, value));
                }
            }
            if row["fill"] == "true" {
                props.push(Prop::flag("fill"));
            }
            emitter.upsert(kind, "_", &props[..]).ok()?;
        }
        Some(emitter.into_inner())
    }
}

#[test]
fn quote_and_round_trip() {
    let text=convert(&json!({"page":3,"items":[{"kind":"text","text":"A \"quote\" +page _ number=2","at":"5,10"}]})).unwrap();
    let back = convert(&json!(String::from_utf8(text).unwrap())).unwrap();
    let result: Value = serde_json::from_slice(&back).unwrap();
    assert_eq!(result[0]["page"], "3");
    assert_eq!(result[0]["text"], "A \"quote\" +page _ number=2");
}

/// The same pad coordinates, private storage and placement as the pickers
/// service. The host only calls this after a user command or a page tap.
pub fn signature(request: &Value) -> Option<Vec<u8>> {
    use crate::color::Color;
    use crate::marks::{self, Kind, Mark, Spot};
    let path = byo_kit::folders::data().join("byo-os/pickers/signature.txt");
    let mut mark = if let Some(input) = request.get("strokes") {
        let mut count = 0;
        let mut strokes = Vec::new();
        for stroke in input.as_array()? {
            let mut points = Vec::new();
            for point in stroke.as_array()? {
                count += 1;
                let (x, y) = (point[0].as_f64()?, point[1].as_f64()?);
                if count > 100_000 || !(0.0..=328.0).contains(&x) || !(0.0..=140.0).contains(&y) {
                    return None;
                }
                points.push(Spot::new(x, y));
            }
            if !points.is_empty() {
                strokes.push(points);
            }
        }
        if strokes.is_empty() {
            return None;
        }
        let mark = Mark::new(Kind::Signature, strokes, Color::BLACK, 3.0);
        byo_kit::files::store(&path, marks::write_one(&mark)).ok()?;
        mark
    } else {
        if std::fs::metadata(&path).ok()?.len() > 4 * 1024 * 1024 {
            return None;
        }
        let saved = std::fs::read_to_string(&path).ok()?;
        marks::read(&saved)
            .into_values()
            .flatten()
            .find(|m| m.kind == Kind::Signature)?
    };
    if let Some(at) = request.get("at") {
        let scale = request["width"].as_f64()? * 0.25 / 328.0;
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let from = mark.frame();
        let (width, height) = (from[2] * scale, from[3] * scale);
        mark.fit_into(
            from,
            [
                at[0].as_f64()? - width / 2.0,
                at[1].as_f64()? - height / 2.0,
                width,
                height,
            ],
        );
        mark.width *= scale;
        return Some(marks::write_one(&mark).into_bytes());
    }
    Some(b"saved".to_vec())
}
