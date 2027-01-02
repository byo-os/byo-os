//! What is in a window, from what its program has drawn: the views of controls say what they are with the names of ARIA, see
//! “What they are” in `services/controls/CONTROLS.md`. Websites and programs of other toolkits say it themselves.

use byo::tree::{ObjectTree, PropValue};
use byo_access::rotor::{Element, Role};
use byo_kit::objects::{Object, is, text};
use byo_kit::plain;
use std::collections::HashMap;

use crate::hub::Place;

/// Nobody listens to more than this at once.
const LONGEST: usize = 5000;
const LONGEST_NAME: usize = 400;
/// Someone could have made more views than anyone can go through.
const MOST: usize = 5000;

/// Whether it isn't there for people
fn is_hidden(object: &Object) -> bool {
    let is_out = |c: &str| matches!(c, "hidden" | "invisible" | "opacity-0");
    is(object, "hidden")
        || text(object, "aria-hidden") == "true"
        || text(object, "class").split_whitespace().any(is_out)
}

fn is_secret(object: &Object) -> bool {
    text(object, "input-purpose") == "password"
}

fn hears(object: &Object, names: &[&str]) -> bool {
    let all = text(object, "events").split(',');
    all.filter_map(|e| e.split_whitespace().next())
        .any(|e| names.contains(&e))
}

/// Large or bold text is what a heading looks like, as nobody says it. 1 is the largest one.
fn level_of(object: &Object) -> u8 {
    if text(object, "role") == "heading" {
        let level = text(object, "aria-level").parse().unwrap_or(2);
        return std::cmp::Ord::clamp(level, 1, 6);
    }
    let (mut size, mut is_bold) = (0, false);
    for class in text(object, "class").split_whitespace() {
        match class {
            "text-4xl" | "text-5xl" | "text-6xl" | "text-3xl" | "text-2xl" => size = 3,
            "text-xl" => size = 2,
            "text-lg" | "text-base" => size = 1,
            "font-semibold" | "font-bold" | "font-medium" => is_bold = true,
            "skin-sheet-title" | "skin-dialog-title" => (size, is_bold) = (2, true),
            _ => {}
        }
    }
    let content = text(object, "content");
    // A number in a large font, such as the temperature, isn't one.
    let is_name = content.chars().any(char::is_alphabetic) && content.chars().count() <= 120;
    match (size, is_bold) {
        _ if !is_name => 0,
        (3, _) => 1,
        (2, _) => 2,
        (1, true) => 3,
        _ => 0,
    }
}

/// What someone can do something with, or what has others in it
pub fn role_of(object: &Object) -> Option<Role> {
    if is_secret(object) {
        return Some(Role::Password);
    }
    let named = Role::named(text(object, "role")).filter(|r| *r != Role::Text);
    match named {
        Some(Role::Group) | None if hears(object, &["textinput"]) => Some(Role::Field),
        Some(Role::Group) | None if hears(object, &["click", "press", "dblclick"]) => {
            Some(Role::Button)
        }
        // It is only worth a word if it has a name.
        Some(Role::Group) if text(object, "aria-label").is_empty() => None,
        role => role,
    }
}

/// The same, without what only hears of clicks for something else: all of a window does, for example. If there are other things in
/// it, it has to look like something that can be pressed.
fn role_in(tree: &ObjectTree, object: &Object) -> Option<Role> {
    let role = role_of(object)?;
    let is_guessed = role == Role::Button && Role::named(text(object, "role")) != Some(role);
    match is_guessed && text(object, "cursor") != "pointer" && has_things(tree, object) {
        true => (!text(object, "aria-label").is_empty()).then_some(Role::Group),
        false => Some(role),
    }
}

fn children<'a>(tree: &'a ObjectTree, object: &Object) -> Vec<&'a Object> {
    let all = object.children.iter().filter_map(|id| tree.get(id));
    let mut all: Vec<&Object> = all.collect();
    let order = |o: &&Object| text(o, "order").parse::<i64>().unwrap_or(0);
    if all.iter().any(|o| order(o) != 0) {
        all.sort_by_key(order);
    }
    all
}

/// All that is written in something
fn words(tree: &ObjectTree, object: &Object, most: usize, out: &mut String) {
    if is_hidden(object) || is_secret(object) || out.len() > most {
        return;
    }
    let content = match object.kind.as_type() {
        Some("text") => plain::line(text(object, "content"), most),
        _ => match text(object, "role") {
            "img" => plain::line(text(object, "aria-label"), LONGEST_NAME),
            _ => String::new(),
        },
    };
    if !content.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&content);
    }
    for child in children(tree, object) {
        words(tree, child, most, out);
    }
}

/// Whether there is something written in it that can be its name
pub fn has_words(tree: &ObjectTree, object: &Object) -> bool {
    let mut all = String::new();
    words(tree, object, LONGEST_NAME, &mut all);
    !all.is_empty()
}

fn has_things(tree: &ObjectTree, object: &Object) -> bool {
    let mut all = object.children.iter().filter_map(|id| tree.get(id));
    all.any(|c| !is_hidden(c) && (role_of(c).is_some() || has_things(tree, c)))
}

fn state_of(object: &Object, element: &mut Element) {
    for (name, value) in &object.props {
        let Some(name) = name.strip_prefix("aria-") else {
            continue;
        };
        let value = match value {
            PropValue::Str(value) => value.as_str(),
            _ => "true",
        };
        match name {
            "label" | "hidden" | "labelledby" | "describedby" | "level" | "valuemin"
            | "valuemax" => {}
            "valuetext" => element.value = plain::line(value, LONGEST_NAME),
            "valuenow" if element.value.is_empty() => element.value = plain::line(value, 60),
            "valuenow" => {}
            name => element
                .state
                .push((name.to_owned(), plain::line(value, 60))),
        }
    }
}

/// What a control is called that doesn't say it: what is written next to it
fn beside(tree: &ObjectTree, object: &Object) -> String {
    let mut at = object;
    for _ in 0..4 {
        let Some(around) = at.parent.as_ref().and_then(|p| tree.get(p)) else {
            break;
        };
        let mut name = String::new();
        for child in children(tree, around) {
            if child.id == at.id {
                break;
            }
            if role_in(tree, child).is_none() && !has_things(tree, child) {
                words(tree, child, 80, &mut name);
            }
        }
        if !name.is_empty() {
            return name;
        }
        at = around;
    }
    String::new()
}

/// One thing, without what is in it
pub fn element(tree: &ObjectTree, object: &Object, depth: usize) -> Option<Element> {
    let Some(role) = role_in(tree, object) else {
        if object.kind.as_type() != Some("text") {
            return None;
        }
        let content = plain::lines(text(object, "content"), LONGEST);
        let content = content.trim();
        // A single sign is a picture, such as an arrow.
        if !content.chars().any(char::is_alphanumeric) && content.chars().count() < 3 {
            return None;
        }
        let level = level_of(object);
        let role = if level > 0 { Role::Heading } else { Role::Text };
        let mut element = Element::new(&object.id, role, content, depth);
        element.level = level;
        return Some(element);
    };
    let mut element = Element::new(&object.id, role, "", depth);
    element.name = plain::line(text(object, "aria-label"), LONGEST_NAME);
    state_of(object, &mut element);
    if role == Role::Heading {
        element.level = level_of(object);
    }
    if role.is_field() {
        if role == Role::Field {
            let mut inside = String::new();
            words(tree, object, LONGEST, &mut inside);
            if inside != element.name {
                element.value = inside;
            }
        }
    } else if element.name.is_empty() && !role.is_container() {
        words(tree, object, LONGEST_NAME, &mut element.name);
    }
    if element.name.is_empty() && role.is_control() {
        element.name = beside(tree, object);
    }
    Some(element)
}

/// Whether it is only the picture of a window of a Wayland or X11 app. What is in there is known by the bus for accessibility,
/// see `bus.rs`.
pub fn is_foreign(id: &str) -> bool {
    id.starts_with("wayland:")
}

struct Walk<'a> {
    tree: &'a ObjectTree,
    pages: &'a HashMap<String, Vec<Element>>,
    websites: &'a mut Vec<String>,
    out: Vec<Element>,
}

impl Walk<'_> {
    /// `is_named` if what is written there is already the name of what is around it
    fn go(&mut self, object: &Object, depth: usize, is_named: bool) {
        if is_hidden(object) || self.out.len() > MOST {
            return;
        }
        if is(object, "page-contents") || is_foreign(&object.id) {
            // What is in others that belong to the same window is in the first one.
            if is_foreign(&object.id) && self.websites.iter().any(|w| is_foreign(w)) {
                return;
            }
            self.websites.push(object.id.clone());
            let page = self.pages.get(&object.id).map_or(&[][..], Vec::as_slice);
            // What is at the top there isn't in whatever comes before it, such as the buttons of the window.
            let top = page.iter().map(|e| e.depth).min().unwrap_or(0);
            self.out.extend(page.iter().cloned().map(|mut e| {
                e.depth = e.depth - top + depth;
                e
            }));
            return;
        }
        let mut depth = depth;
        let mut is_named = is_named;
        match element(self.tree, object, depth) {
            Some(e) if matches!(e.role, Role::Text | Role::Heading) => {
                if !is_named {
                    self.out.push(e);
                }
            }
            Some(e) => {
                let is_container = e.role.is_container();
                let goes_on = !e.role.is_field();
                self.out.push(e);
                if !goes_on {
                    return;
                }
                depth += 1;
                is_named = !is_container;
            }
            None => {}
        }
        for child in children(self.tree, object) {
            self.go(child, depth, is_named);
        }
    }
}

/// Everything in a view, in the order that it is read in. `websites` are those whose contents are somewhere else.
pub fn elements(
    tree: &ObjectTree,
    view: &str,
    pages: &HashMap<String, Vec<Element>>,
    websites: &mut Vec<String>,
) -> Vec<Element> {
    let mut walk = Walk {
        tree,
        pages,
        websites,
        out: Vec::new(),
    };
    if let Some(object) = tree.get(&view.to_owned()) {
        walk.go(object, 0, false);
    }
    walk.out
}

/// What a browser says about what is on a page. All of it is from the website.
pub fn of_page(view: &str, nodes: &str) -> Vec<Element> {
    let nodes: serde_json::Value = serde_json::from_str(nodes).unwrap_or_default();
    let all = nodes.as_array().into_iter().flatten().take(MOST);
    let all = all.filter_map(|node| {
        let text = |name: &str, most| plain::lines(node[name].as_str().unwrap_or_default(), most);
        let id = node["id"].as_i64()?;
        let kind = node["role"].as_str()?;
        let role = Role::named(kind)?;
        let depth = node["level"].as_u64().unwrap_or(0).min(60) as usize;
        let mut element = Element::new(&format!("{view}#{id}"), role, "", depth);
        element.name = text("name", LONGEST).trim().to_owned();
        element.value = text("value", LONGEST);
        for state in text("state", 400).split([',', ' ']) {
            let (name, value) = state.split_once('=').unwrap_or((state, "true"));
            if !name.is_empty() {
                element.state.push((name.to_owned(), value.to_owned()));
            }
        }
        if role == Role::Heading {
            let level = kind.strip_prefix('h').and_then(|l| l.parse().ok());
            let level = level.or_else(|| element.state("level")?.parse().ok());
            element.level = level.unwrap_or(2);
            element.state.retain(|(name, _)| name != "level");
        }
        let is_empty = element.name.is_empty() && element.value.is_empty();
        // Whoever can’t see an image has to hear at least that it is there, and can have it described.
        (!is_empty || role.is_control() || role == Role::Image).then_some(element)
    });
    all.collect()
}

/// What something on the screen belongs to: the control that it is a part of, or else the text. `None` if there is nothing to
/// say about it, and the view if it is a website.
pub fn around(tree: &ObjectTree, id: &str) -> Option<Result<Element, String>> {
    let mut found: Option<Element> = None;
    let mut at = tree.get(&id.to_owned());
    while let Some(object) = at {
        if is(object, "page-contents") || is_foreign(&object.id) {
            return Some(Err(object.id.clone()));
        }
        if is_hidden(object) {
            return None;
        }
        if let Some(element) = element(tree, object, 0) {
            let is_better =
                element.role.is_control() && found.as_ref().is_none_or(|f| !f.role.is_control());
            if is_better || found.is_none() && !element.role.is_container() {
                found = Some(element);
            }
        }
        at = object.parent.as_ref().and_then(|p| tree.get(p));
    }
    found.map(Ok)
}

pub fn is_in(tree: &ObjectTree, id: &str, around: &str) -> bool {
    let mut at = Some(id);
    while let Some(id) = at {
        if id == around {
            return true;
        }
        at = tree.get(&id.to_owned()).and_then(|o| o.parent.as_deref());
    }
    false
}

/// The controls that one sees and can press, with where they are, from the top to the bottom. `places` has the one in front first.
pub fn controls(tree: &ObjectTree, places: &[(String, Place)]) -> Vec<(Element, Place)> {
    let mut all: Vec<(Element, Place)> = Vec::new();
    for (i, (id, place)) in places.iter().enumerate() {
        let Some(object) = tree.get(id).filter(|o| !is_hidden(o)) else {
            continue;
        };
        let Some(element) = element(tree, object, 0).filter(|e| e.role.is_control()) else {
            continue;
        };
        if element.state("disabled") == Some("true") || place[2] < 6.0 || place[3] < 6.0 {
            continue;
        }
        // Something else may be in front of it. What is in it is, of course.
        let (x, y) = crate::hub::middle(*place);
        let is_there =
            |p: &Place| (p[0]..p[0] + p[2]).contains(&x) && (p[1]..p[1] + p[3]).contains(&y);
        let front = places[..i]
            .iter()
            .filter(|(other, p)| is_there(p) && !is_through(tree, other));
        if front.into_iter().any(|(other, _)| !is_in(tree, other, id)) {
            continue;
        }
        all.push((element, *place));
    }
    // A button that is the only thing in another one is the same.
    let same = |a: &Place, b: &Place| (0..4).all(|i| (a[i] - b[i]).abs() < 3.0);
    let mut out: Vec<(Element, Place)> = Vec::new();
    for (element, place) in all {
        if !out.iter().any(|(_, p)| same(p, &place)) {
            out.push((element, place));
        }
    }
    out.sort_by(|(_, a), (_, b)| {
        let row = |p: &Place| (p[1] / 12.0).round();
        row(a).total_cmp(&row(b)).then(a[0].total_cmp(&b[0]))
    });
    out
}

/// Whether what is behind it gets the pointer
fn is_through(tree: &ObjectTree, id: &str) -> bool {
    let mut at = tree.get(&id.to_owned());
    while let Some(object) = at {
        let class = text(object, "class");
        if class.contains("pointer-events-none") || text(object, "pointer-events") == "none" {
            return true;
        }
        at = object.parent.as_ref().and_then(|p| tree.get(p));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn tree(text: &str) -> ObjectTree {
        let mut tree = ObjectTree::new();
        tree.apply(&parse(text).unwrap(), str::to_owned, |_, _| ());
        tree
    }

    const WINDOW: &str = "+view a:w {
        +text a:title content='Wi-Fi' class='text-xl font-bold'
        +view a:row { +text a:label content='Ask to join' +view a:s role=switch aria-checked=true events=click }
        +view a:save role=button events=click { +text a:save-t content=Save }
        +view a:list role=listbox aria-label=Networks {
          +view a:one role=option aria-selected=true { +text a:one-t content=Home +view a:info role=button aria-label=Details }
          +view a:two role=option aria-selected=false { +text a:two-t content=Office } }
        +view a:pass role=textbox input-purpose=password aria-label=Password { +text a:p content=hunter2 }
        +view a:gone class=hidden { +text a:g content=Nothing }
        +view a:web page-contents }";

    #[test]
    fn what_is_in_a_window() {
        let tree = tree(WINDOW);
        let nodes = r#"[{"id":4,"level":1,"role":"h1","name":"News"},{"id":5,"level":2,"role":"link","name":"More","state":"visited"}]"#;
        let pages = HashMap::from([("a:web".to_owned(), of_page("a:web", nodes))]);
        let mut websites = Vec::new();
        let all = elements(&tree, "a:w", &pages, &mut websites);
        let shown: Vec<String> = all
            .iter()
            .map(|e| format!("{} {:?} {}", e.depth, e.role, e.name))
            .collect();
        assert_eq!(
            shown,
            [
                "0 Heading Wi-Fi",
                "0 Text Ask to join",
                "0 Switch Ask to join",
                "0 Button Save",
                "0 List Networks",
                "1 Item Home",
                "2 Button Details",
                "1 Item Office",
                "0 Password Password",
                "0 Heading News",
                "1 Link More",
            ]
        );
        assert_eq!(websites, ["a:web"]);
        assert!(all.iter().all(|e| !e.text().contains("hunter")));
        assert!(all[2].is("checked"));
        assert_eq!((all[0].level, all[9].level), (2, 1));
    }

    #[test]
    fn what_is_below_a_finger() {
        let tree = tree(WINDOW);
        let at = |id| around(&tree, id).map(|e| e.map(|e| e.name));
        assert_eq!(at("a:save-t"), Some(Ok("Save".into())));
        assert_eq!(at("a:two-t"), Some(Ok("Office".into())));
        assert_eq!(at("a:label"), Some(Ok("Ask to join".into())));
        assert_eq!(at("a:web"), Some(Err("a:web".into())));
        assert_eq!(at("a:g"), None);
    }

    #[test]
    fn what_can_be_pressed() {
        let tree = tree(WINDOW);
        let place = |id: &str, p| (id.to_owned(), p);
        let places = [
            place("b:cover", [0.0, 0.0, 100.0, 30.0]),
            place("a:save-t", [10.0, 40.0, 40.0, 20.0]),
            place("a:save", [0.0, 35.0, 80.0, 30.0]),
            place("a:s", [0.0, 0.0, 40.0, 20.0]),
        ];
        let all = controls(&tree, &places);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0.name, "Save");
    }
}
