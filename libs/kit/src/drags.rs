//! What people drag out of an app. There can be several things at once, as some are held on the shelf for later
//! without the app knowing about it. See “Holding” in `system/compositor/CLIPBOARD.md`.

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
