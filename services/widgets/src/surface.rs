//! A place where something is drawn, and what is there now, so that only what is different has to be sent.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::page::Page;

use crate::ui::Element;

/// What was drawn last, by ID
#[derive(Debug, Default)]
pub struct Drawn {
    all: HashMap<String, Was>,
    /// What is at the top, in this order
    top: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct Was {
    kind: &'static str,
    props: Vec<Prop>,
    parent: String,
    children: Vec<String>,
}

impl Drawn {
    /// Have exactly `new` in the view `place`.
    pub fn update(&mut self, place: &str, new: &[Element], page: &mut Page) {
        let mut now = HashMap::new();
        note(new, place, &mut now);
        // What is in something that goes away goes with it.
        let is_gone = |id: &str| {
            now.get(id)
                .is_none_or(|n: &Was| n.kind != self.all[id].kind)
        };
        let mut gone: Vec<&String> = self.all.keys().filter(|id| is_gone(id)).collect();
        gone.sort();
        for id in gone {
            let was = &self.all[id];
            let is_alone = !self.all.contains_key(&was.parent) || !is_gone(&was.parent);
            // Something that has moved out of it has to do that first, and is put there again below.
            if is_alone {
                page.remove(was.kind, id);
            }
        }
        let top: Vec<String> = new.iter().map(|e| e.id.clone()).collect();
        let has_changed = top != self.top || new.iter().any(|e| self.is_other(e, place, &now));
        if has_changed && !new.is_empty() {
            page.patch_with("view", place, |page| self.put(new, place, &now, page));
        }
        self.all = now;
        self.top = top;
    }

    /// Draw all of it in a new place.
    pub fn draw(&mut self, place: &str, new: &[Element], page: &mut Page) {
        self.all.clear();
        self.top = new.iter().map(|e| e.id.clone()).collect();
        note(new, place, &mut self.all);
        new.iter().for_each(|e| whole(e, page));
    }

    /// The pictures that are in it
    pub fn images(&self) -> impl Iterator<Item = String> {
        let props = self.all.values().flat_map(|w| &w.props);
        props.filter_map(|p| match p {
            Prop::Value { key, value } if key == "background-image" => Some(value.to_string()),
            _ => None,
        })
    }

    /// Whether the element or something in it isn't as it was
    fn is_other(&self, element: &Element, parent: &str, now: &HashMap<String, Was>) -> bool {
        self.all.get(&element.id) != now.get(&element.id)
            || self.all.get(&element.id).is_none_or(|w| w.parent != parent)
            || element
                .children
                .iter()
                .any(|c| self.is_other(c, &element.id, now))
    }

    fn put(&self, new: &[Element], parent: &str, now: &HashMap<String, Was>, page: &mut Page) {
        for element in new {
            if !self.is_other(element, parent, now) {
                // Mentioned for the order
                page.patch(element.kind, &element.id, &[]);
                continue;
            }
            let old = self.all.get(&element.id);
            let Some(old) = old.filter(|o| o.kind == element.kind && o.parent == parent) else {
                whole(element, page);
                continue;
            };
            if old.props != element.props {
                page.put(element.kind, &element.id, &element.props);
            }
            if element.children.is_empty() {
                if old.props == element.props {
                    page.patch(element.kind, &element.id, &[]);
                }
            } else {
                let inside = |page: &mut Page| self.put(&element.children, &element.id, now, page);
                page.patch_with(element.kind, &element.id, inside);
            }
        }
    }
}

fn whole(element: &Element, page: &mut Page) {
    match element.children.is_empty() {
        true => page.put(element.kind, &element.id, &element.props),
        false => page.put_with(element.kind, &element.id, &element.props, |page| {
            element.children.iter().for_each(|c| whole(c, page));
        }),
    }
}

fn note(all: &[Element], parent: &str, known: &mut HashMap<String, Was>) {
    for element in all {
        let was = Was {
            kind: element.kind,
            props: element.props.clone(),
            parent: parent.to_owned(),
            children: element.children.iter().map(|c| c.id.clone()).collect(),
        };
        known.insert(element.id.clone(), was);
        note(&element.children, &element.id, known);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo::tree::ObjectTree;
    use byo_kit::out::val;

    /// `a(b c)` is a view `a` with two in it. `a=1` has a prop, and `t!a` is a text.
    fn read(text: &str) -> Vec<Element> {
        let mut all: Vec<Vec<Element>> = vec![Vec::new()];
        for part in text
            .replace('(', " ( ")
            .replace(')', " ) ")
            .split_whitespace()
        {
            match part {
                "(" => all.push(Vec::new()),
                ")" => {
                    let children = all.pop().unwrap();
                    all.last_mut().unwrap().last_mut().unwrap().children = children;
                }
                name => {
                    let (name, value) = name.split_once('=').unwrap_or((name, "0"));
                    let is_text = name.starts_with("t!");
                    all.last_mut().unwrap().push(Element {
                        kind: if is_text { "text" } else { "view" },
                        id: name.trim_start_matches("t!").to_owned(),
                        props: vec![val("n", value)],
                        children: Vec::new(),
                    });
                }
            }
        }
        all.remove(0)
    }

    fn show(tree: &ObjectTree, id: &str) -> String {
        let object = tree.get(&id.to_owned()).unwrap();
        let children: Vec<_> = object.children.iter().map(|c| show(tree, c)).collect();
        let kind = object.kind.as_type().unwrap();
        format!("{kind}:{id}{:?}[{}]", object.props, children.join(" "))
    }

    #[test]
    fn it_ends_up_the_same() {
        let all = [
            "a b c",
            "a=1 b c",
            "c b a",
            "a(x y) b(z)",
            "a(y) b(z x)",
            "a(y(x)) b",
            "b",
            "t!b",
            "b(t!x a)",
            "t!x(a)",
            "a(b(c))",
            "c",
            "",
        ];
        for from in all {
            for to in all {
                let mut tree = ObjectTree::new();
                let mut drawn = Drawn::default();
                let mut page = Page::new(());
                page.view("p", "", |page| drawn.draw("p", &read(from), page));
                let mut send = |page: Page| {
                    let commands = parse(std::str::from_utf8(&page.commands).unwrap()).unwrap();
                    tree.apply(&commands, str::to_owned, |_, _| ());
                    (show(&tree, "p"), tree.len())
                };
                send(page);
                let mut page = Page::new(());
                drawn.update("p", &read(to), &mut page);
                let changed = send(page);
                let mut page = Page::new(());
                page.remove("view", "p");
                page.view("p", "", |page| drawn.draw("p", &read(to), page));
                assert_eq!(changed, send(page), "{from} → {to}");
            }
        }
    }

    #[test]
    fn only_what_is_different() {
        let mut drawn = Drawn::default();
        drawn.draw("p", &read("a(b=1 c) d"), &mut Page::new(()));
        let mut page = Page::new(());
        drawn.update("p", &read("a(b=1 c) d"), &mut page);
        assert!(page.commands.is_empty());
        drawn.update("p", &read("a(b=2 c) d"), &mut page);
        let text = String::from_utf8(page.commands).unwrap();
        assert!(text.contains("+view b n=2"), "{text}");
        assert!(
            !text.contains("+view c") && !text.contains("+view a"),
            "{text}"
        );
    }
}
