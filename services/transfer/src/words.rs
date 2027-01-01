//! Sentences about what is sent, each as a whole, as other languages need other words and endings in them

use byo_kit::{tr, trn};

/// What is sent or has come
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Text,
    Link,
    /// Nothing is known about them.
    Files,
    /// A file or folder, with its name
    One(String),
    Many(u64),
}

impl What {
    /// What there are `count` of, if nothing else is known. `names` can be fewer.
    pub fn of(names: &[String], count: u64) -> Self {
        match names {
            [one] => Self::One(one.clone()),
            _ => Self::Many(count),
        }
    }

    /// On its own, such as in a list
    pub fn name(&self) -> String {
        match self {
            // Translators: What was sent, on its own in a list, next to “a link” and “files”
            Self::Text => tr!("text").into(),
            Self::Link => tr!("a link").into(),
            Self::Files => tr!("files").into(),
            Self::One(name) => quoted(name),
            Self::Many(count) => trn!("{count} item", "{count} items", *count),
        }
    }

    pub fn sending(&self) -> String {
        match self {
            Self::Text => tr!("Sending text").into(),
            Self::Link => tr!("Sending a link").into(),
            Self::Files => tr!("Sending files").into(),
            Self::One(name) => tr!("Sending “{name}”", name),
            Self::Many(count) => trn!("Sending {count} item", "Sending {count} items", *count),
        }
    }

    pub fn sent(&self) -> String {
        match self {
            Self::Text => tr!("Sent text").into(),
            Self::Link => tr!("Sent a link").into(),
            Self::Files => tr!("Sent files").into(),
            Self::One(name) => tr!("Sent “{name}”", name),
            Self::Many(count) => trn!("Sent {count} item", "Sent {count} items", *count),
        }
    }

    pub fn not_sent(&self) -> String {
        match self {
            Self::Text => tr!("Couldn’t send text").into(),
            Self::Link => tr!("Couldn’t send a link").into(),
            Self::Files => tr!("Couldn’t send files").into(),
            Self::One(name) => tr!("Couldn’t send “{name}”", name),
            Self::Many(count) => trn!(
                "Couldn’t send {count} item",
                "Couldn’t send {count} items",
                *count
            ),
        }
    }

    pub fn receiving(&self) -> String {
        match self {
            Self::Text => tr!("Receiving text").into(),
            Self::Link => tr!("Receiving a link").into(),
            Self::Files => tr!("Receiving files").into(),
            Self::One(name) => tr!("Receiving “{name}”", name),
            Self::Many(count) => {
                trn!("Receiving {count} item", "Receiving {count} items", *count)
            }
        }
    }

    pub fn not_received(&self) -> String {
        match self {
            Self::Text => tr!("Couldn’t receive text").into(),
            Self::Link => tr!("Couldn’t receive a link").into(),
            Self::Files => tr!("Couldn’t receive files").into(),
            Self::One(name) => tr!("Couldn’t receive “{name}”", name),
            Self::Many(count) => trn!(
                "Couldn’t receive {count} item",
                "Couldn’t receive {count} items",
                *count
            ),
        }
    }

    /// The question before it is received. `from` is a person or device.
    pub fn accept(&self, from: &str) -> String {
        match self {
            Self::Text => tr!("Accept text from {from}?", from),
            Self::Link => tr!("Accept a link from {from}?", from),
            Self::Files => tr!("Accept files from {from}?", from),
            Self::One(name) => tr!("Accept “{name}” from {from}?", name, from),
            Self::Many(count) => trn!(
                "Accept {count} item from {from}?",
                "Accept {count} items from {from}?",
                *count,
                from
            ),
        }
    }

    /// In which folder it is now
    pub fn is_in(&self, folder: &str) -> String {
        match self {
            Self::One(name) => tr!("“{name}” is in “{folder}”.", name, folder),
            Self::Many(count) => trn!(
                "{count} item is in “{folder}”.",
                "{count} items are in “{folder}”.",
                *count,
                folder
            ),
            _ => tr!("The files are in “{folder}”.", folder),
        }
    }

    /// Who has sent it into which folder
    pub fn came(&self, from: &str, folder: &str) -> String {
        match self {
            Self::One(name) => tr!("{from} sent “{name}” to “{folder}”.", from, name, folder),
            Self::Many(count) => trn!(
                "{from} sent {count} item to “{folder}”.",
                "{from} sent {count} items to “{folder}”.",
                *count,
                from,
                folder
            ),
            _ => tr!("{from} sent files to “{folder}”.", from, folder),
        }
    }

    /// The question before a link to it is made
    pub fn link(&self) -> String {
        match self {
            Self::One(name) => tr!("Create a link to “{name}”?", name),
            Self::Many(count) => trn!(
                "Create a link to {count} item?",
                "Create a link to {count} items?",
                *count
            ),
            _ => tr!("Create a link to this text?").into(),
        }
    }

    pub fn link_is_ready(&self) -> String {
        match self {
            Self::One(name) => tr!("The link to “{name}” is ready", name),
            Self::Many(count) => trn!(
                "The link to {count} item is ready",
                "The link to {count} items is ready",
                *count
            ),
            _ => tr!("The link to your text is ready").into(),
        }
    }
}

/// A name in the quotation marks of the language
pub fn quoted(name: &str) -> String {
    tr!("“{name}”", name)
}

/// What is said if some things weren't readable
pub fn left_out(count: u64) -> String {
    trn!(
        "{count} item couldn’t be read and wasn’t sent.",
        "{count} items couldn’t be read and weren’t sent.",
        count
    )
}
