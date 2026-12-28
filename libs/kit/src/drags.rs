//! What people drag out of an app. There can be several things at once, as some are held on the shelf for later
//! without the app knowing about it. See “Holding” in `system/compositor/CLIPBOARD.md`.

use byo::Prop;

use crate::out::val;
use crate::page::{Page, shorten};

/// What is at the pointer while someone drags something: a small box with an icon and a name
pub struct Badge<'a> {
    pub types: &'a str,
    /// Such as `copy,move`
    pub actions: &'a str,
    /// The names of its icon, if it has one
    pub icon: &'a str,
    pub title: &'a str,
    pub more: Vec<Prop>,
}

impl Badge<'_> {
    pub fn draw<I>(self, id: &str, seat: &str, page: &mut Page<I>) {
        let mut props = vec![
            val("types", self.types),
            val("actions", self.actions),
            val("x", "10"),
            val("y", "10"),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        props.extend(self.more);
        page.put_with("drag", id, &props, |page| {
            let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                         border-line shadow-lg";
            page.view(&format!("{id}-box"), class, |page| {
                if !self.icon.is_empty() {
                    let icon = [
                        val("name", self.icon),
                        val("size", "18"),
                        val("class", "shrink-0"),
                    ];
                    page.put("icon", &format!("{id}-icon"), &icon);
                }
                let class = "text-sm text-fg whitespace-nowrap";
                page.text(&format!("{id}-text"), &shorten(self.title, 30), class);
            });
        });
    }
}

/// By the ID of their `drag`
#[derive(Debug)]
pub struct Drags<T>(Vec<(String, T)>);

impl<T> Default for Drags<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// The ID that this client has given to something, if it is its own. Events have the whole one.
fn own<'a>(id: &'a str, client: &str) -> Option<&'a str> {
    match id.split_once(':') {
        Some((owner, id)) => (owner == client).then_some(id),
        None => Some(id),
    }
}

impl<T> Drags<T> {
    pub fn add(&mut self, id: String, what: T) {
        self.0.push((id, what));
    }

    /// `None` if it isn't from here
    pub fn get(&self, id: &str, client: &str) -> Option<&T> {
        let id = own(id, client)?;
        self.0.iter().find(|(own, _)| own == id).map(|(_, t)| t)
    }

    /// It is over. Also returns the ID to destroy.
    pub fn remove(&mut self, id: &str, client: &str) -> Option<(String, T)> {
        let id = own(id, client)?;
        let at = self.0.iter().position(|(own, _)| own == id)?;
        Some(self.0.remove(at))
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, (String, T)> {
        self.0.iter_mut()
    }

    /// The one that was dragged last
    pub fn last(&self) -> Option<&(String, T)> {
        self.0.last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_at_once() {
        let mut drags = Drags::default();
        drags.add("drag1".to_owned(), 'a');
        drags.add("drag2".to_owned(), 'b');
        assert_eq!(drags.get("notes:drag1", "notes"), Some(&'a'));
        assert_eq!(drags.get("drag2", "notes"), Some(&'b'));
        assert_eq!(drags.get("files:drag1", "notes"), None);
        assert_eq!(drags.remove("files:drag1", "notes"), None);
        let gone = drags.remove("notes:drag1", "notes");
        assert_eq!(gone, Some(("drag1".to_owned(), 'a')));
        assert_eq!(drags.get("drag1", "notes"), None);
        assert_eq!(drags.last().map(|(id, _)| id.as_str()), Some("drag2"));
        assert_eq!(drags.iter_mut().count(), 1);
    }
}
