//! The IDs of what a map is made of.

/// What all of them start with, so that a program can have several maps. It is empty for the only one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ids(String);

impl Ids {
    pub fn new(start: impl Into<String>) -> Self {
        Self(start.into())
    }

    pub fn of(&self, name: &str) -> String {
        format!("{}{name}", self.0)
    }

    /// Without the start, if it is one of this map
    pub fn name<'a>(&self, id: &'a str) -> Option<&'a str> {
        id.strip_prefix(&*self.0)
    }
}
