//! A mounted character-view gets a private namespace for the virtual grid.
//! Only semantic events cross back to the controller.
use byo::Prop;
use byo_characters::{
    data::DATA,
    used::{self, Used},
    view::{Settings, Told, View},
};
use byo_kit::{page::Page, props::get};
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
        .as_object()
        .into_iter()
        .flatten()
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
    // The service writes this. What is on the screen stays where it is until
    // something else is shown.
    if input["event"].is_null()
        && let Some(picker) = picker.as_mut()
    {
        picker.used = Used::load(&used::path());
    }
    if let Some(message) = input["message"].as_str() {
        let Picker { view, used } = picker.as_mut()?;
        match message {
            "navigate" => {
                let text = get(&props, "text").unwrap_or_default();
                view.show(get(&props, "category"), text, used, &mut page);
                told.push(Told::Shown);
            }
            "reveal" => {
                let (item, _) = byo_characters::text_of(&props).and_then(|s| DATA.item(&s))?;
                let is_other = view.reveal(item, used, &mut page);
                told.push(if is_other { Told::Shown } else { Told::Selected });
            }
            "focus" => page.focus("unicode-grid", ""),
            _ => return None,
        }
    } else if input["refresh"] == true {
        let Picker { view, used } = picker.as_mut()?;
        view.refresh(used, &mut page);
        if view.has_favorites() {
            told.push(Told::Shown);
        }
    } else if let Some(event) = input["event"].as_str() {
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
            let used = Used::load(&used::path());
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
    #[test]
    fn messages_show_and_select_as_in_the_service() {
        let mut picker = None;
        let mut run = |input: Value| {
            let answer = exchange(&mut picker, &input)?;
            Some(serde_json::from_slice::<Value>(&answer).unwrap())
        };
        let reveal = json!({"message":"reveal","props":{"code":"2192"}});
        assert!(run(reveal.clone()).is_none(), "there is no view yet");
        run(json!({"props":{"category":"emoji-smileys"}})).unwrap();
        let shown = run(reveal.clone()).unwrap();
        assert_eq!(shown["events"][0]["kind"], "navigate");
        assert_eq!(shown["events"][1]["props"]["text"], "→");
        // It is there already.
        let again = run(reveal).unwrap();
        assert_eq!(again["events"].as_array().unwrap().len(), 1);
        assert_eq!(again["events"][0]["kind"], "select");
        // Each one is answered, as the app counts them.
        let place = json!({"message":"navigate","props":{"category":"block-2190","text":""}});
        for _ in 0..2 {
            let shown = run(place.clone()).unwrap();
            assert_eq!(shown["events"][0]["kind"], "navigate");
            assert_eq!(shown["events"][0]["props"]["category"], "block-2190");
        }
        let other = run(json!({"refresh":true})).unwrap();
        assert_eq!(other["events"], json!([]));
    }
}
