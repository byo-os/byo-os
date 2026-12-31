//! A mounted character-view gets a private namespace for the virtual grid.
//! Only semantic events cross back to the controller.
use byo::Prop;
use byo_characters::{
    used::Used,
    view::{Settings, Told, View},
};
use byo_kit::page::Page;
use serde_json::{Value, json};

pub struct Picker {
    view: View,
    used: Used,
}

fn fields(props: Vec<Prop>) -> Value {
    props
        .into_iter()
        .filter_map(|p| match p {
            Prop::Value { key, value } => Some((key.to_string(), json!(value.to_string()))),
            Prop::Boolean { key } => Some((key.to_string(), json!(true))),
            _ => None,
        })
        .collect()
}

pub fn exchange(picker: &mut Option<Picker>, input: &Value) -> Option<Vec<u8>> {
    let props = input["props"]
        .as_object()?
        .iter()
        .filter_map(|(key, value)| {
            if value == true {
                Some(Prop::flag(key.as_str()))
            } else {
                value.as_str().map(|v| Prop::val(key.as_str(), v))
            }
        })
        .collect::<Vec<_>>();
    let mut page = Page::new(());
    let mut told = vec![];
    if let Some(event) = input["event"].as_str() {
        let part = input["id"].as_str()?.strip_prefix("unicode-")?;
        let Picker { view, used } = picker.as_mut()?;
        view.event(event, part, &props, used, &mut page, &mut told);
    } else {
        let settings = Settings::parse(&props);
        if let Some(Picker { view, used }) = picker {
            let changed = view.set(settings, used);
            view.update(used, &mut page);
            if changed {
                view.scroll(&mut page);
                told.push(Told::Shown);
            }
        } else {
            let used = Used::read("");
            let mut view = View::new("unicode".into(), settings, false, &used);
            view.draw(&used, &mut page);
            *picker = Some(Picker { view, used });
            told.push(Told::Shown);
        }
    }
    let Picker { view, used } = picker.as_ref()?;
    let mut events = vec![];
    for action in told {
        let kind = match action {
            Told::Shown => {
                events.push(json!({"kind":"navigate","props":fields(view.place())}));
                "select"
            }
            Told::Selected => "select",
            Told::Chosen { .. } | Told::Opened => "open",
            _ => continue,
        };
        let about = view.about(used);
        if !about.is_empty() {
            events.push(json!({"kind":kind,"props":fields(about)}));
        }
    }
    serde_json::to_vec(&json!({"page":String::from_utf8(page.commands).ok()?,"events":events})).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_cells_follow_search_and_return_the_original_character() {
        let mut picker = None;
        let mut run = |input: Value| {
            serde_json::from_slice::<Value>(&exchange(&mut picker, &input).unwrap()).unwrap()
        };
        let initial = run(json!({"props":{"category":"block-2190","picks":true}}));
        assert!(
            initial["page"]
                .as_str()
                .unwrap()
                .contains("+grid-view unicode-grid")
        );
        let click = run(json!({"event":"click","id":"unicode-c2","props":{}}));
        assert_eq!(click["events"][0]["kind"], "open");
        assert_eq!(click["events"][0]["props"]["text"], "→");
        let search =
            run(json!({"props":{"category":"emoji-smileys","picks":true,"text":"rocket"}}));
        assert_eq!(search["events"][0]["kind"], "navigate");
        let open = run(json!({"event":"open","id":"unicode-grid","props":{"index":"0"}}));
        assert_eq!(open["events"][0]["props"], search["events"][1]["props"]);
        assert!(
            open["events"][0]["props"]["text"]
                .as_str()
                .is_some_and(|t| !t.is_empty())
        );
        let missing = run(json!({"event":"open","id":"unicode-grid","props":{"index":"9999999"}}));
        assert_eq!(missing["events"], json!([]));
    }
}
