//! Text that people have copied in an app, until they copy something else.
//!
//! It is a `clipboard` object, and others get the text with `?paste`. If the app ends, `byo-clipboard` has it.

use byo::Prop;
use byo::mime::{self, TEXT};

use crate::out::val;
use crate::page::Page;
use crate::props::get;

const TYPES: [&str; 2] = [TEXT, "text/plain"];

/// The answer to a `?paste` with these props of something that is only text, such as what someone drags
pub fn give(text: &str, props: &[Prop]) -> Vec<Prop> {
    let wanted = get(props, "type").unwrap_or("*/*");
    match mime::choose(&TYPES, wanted) {
        Some(kind) => vec![val("type", kind), val("text", text)],
        None => vec![val("error", "no-such-type")],
    }
}

#[derive(Default)]
pub struct Copied {
    count: u64,
    /// The object, and the text in it
    now: Option<(String, String)>,
}

impl Copied {
    /// Someone has copied `text`. `seat` can be empty.
    pub fn put<I>(&mut self, page: &mut Page<I>, text: impl Into<String>, seat: &str) {
        self.count += 1;
        let id = format!("copy{}", self.count);
        let mut props = vec![val("types", TYPES.join(", "))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        page.put("clipboard", &id, &props);
        self.drop(page);
        self.now = Some((id, text.into()));
    }

    /// Someone has copied something else.
    pub fn drop<I>(&mut self, page: &mut Page<I>) {
        if let Some((old, _)) = self.now.take() {
            page.remove("clipboard", &old);
        }
    }

    /// The object that has it now
    pub fn id(&self) -> Option<&str> {
        self.now.as_ref().map(|(id, _)| &**id)
    }

    pub fn text(&self) -> Option<&str> {
        self.now.as_ref().map(|(_, text)| &**text)
    }

    /// The answer to a request, if it is one for this text. `target` can have the name of the app in front.
    pub fn answer(&self, kind: &str, target: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let target = target.rsplit(':').next().unwrap_or_default();
        let (_, text) = self.now.as_ref().filter(|(id, _)| id == target)?;
        if kind != "paste" {
            return None;
        }
        Some(give(text, props))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_one_is_there() {
        let mut copied = Copied::default();
        let mut page = Page::new(());
        copied.put(&mut page, "one", "");
        copied.put(&mut page, "two", "c:s");
        let text = String::from_utf8(page.commands).unwrap();
        assert!(text.contains("-clipboard copy1"), "{text}");
        assert!(!text.contains("-clipboard copy2"), "{text}");
        assert_eq!(copied.text(), Some("two"));
        let paste = |id, kind| copied.answer("paste", id, &[val("type", kind)]);
        assert_eq!(paste("copy1", "text/plain"), None);
        let answer = paste("app:copy2", "text/*").unwrap();
        assert_eq!(get(&answer, "text"), Some("two"));
        let answer = paste("copy2", "image/png").unwrap();
        assert_eq!(get(&answer, "error"), Some("no-such-type"));
        assert_eq!(copied.answer("other", "copy2", &[]), None);
    }
}
