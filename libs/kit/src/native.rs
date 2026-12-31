//! Which widgets of its own a platform has, for daemons that would draw them otherwise. See `platforms/PLATFORMS.md`, and
//! `platforms/WIDGETS.md` for what is in such an object. Send `#observe native-widgets, appearance`, and give each command to
//! [`Native::learn`].

use std::collections::{HashMap, HashSet};

use byo::{Command, Prop};

use crate::props::{get, has};

/// The type of the object with the names of the widgets
pub const TYPE: &str = "native-widgets";

/// The prop of the `appearance` that says whose look people want, and the value for ours
const LOOK: &str = "look";
const OURS: &str = "byo";

#[derive(Debug, Clone, Default)]
pub struct Native {
    /// What each backend has, by the ID of its object
    backends: HashMap<String, HashSet<String>>,
    /// People want our look, whatever there is.
    is_off: bool,
}

impl Native {
    /// Returns whether [`Self::has`] may answer something else now, so that everything has to be drawn again.
    pub fn learn(&mut self, command: &Command) -> bool {
        let (Command::Upsert { kind, .. }
        | Command::Patch { kind, .. }
        | Command::Destroy { kind, .. }) = command
        else {
            return false;
        };
        let is_look = &**kind == "appearance";
        if !is_look && &**kind != TYPE {
            return false;
        }
        let old = self.types();
        match command {
            Command::Upsert { props, .. } if is_look => {
                self.is_off = get(props, LOOK) == Some(OURS);
            }
            Command::Patch { props, .. } if is_look && has(props, LOOK) => {
                self.is_off = get(props, LOOK) == Some(OURS);
            }
            Command::Destroy { .. } if is_look => self.is_off = false,
            _ if is_look => {}
            Command::Upsert { id, props, .. } => self.set(id, props),
            Command::Patch { id, props, .. } if has(props, "types") => self.set(id, props),
            Command::Destroy { id, .. } => {
                self.backends.remove(&**id);
            }
            _ => {}
        }
        self.types() != old
    }

    fn set(&mut self, id: &str, props: &[Prop]) {
        let types = get(props, "types").unwrap_or_default();
        let types = types.split_whitespace().map(str::to_owned).collect();
        self.backends.insert(id.to_owned(), types);
    }

    /// Whether to make a `native` object with this `widget` instead of drawing it
    pub fn has(&self, widget: &str) -> bool {
        // Each of them shows the same objects, so all have to know it.
        !self.is_off
            && !self.backends.is_empty()
            && self.backends.values().all(|types| types.contains(widget))
    }

    /// All that it has
    fn types(&self) -> HashSet<String> {
        let all = self.backends.values().flatten();
        all.filter(|name| self.has(name)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn learn(native: &mut Native, commands: &str) -> bool {
        let commands = parse(commands).unwrap();
        commands
            .iter()
            .fold(false, |is_new, c| native.learn(c) | is_new)
    }

    #[test]
    fn nothing_without_a_backend() {
        let mut native = Native::default();
        assert!(!native.has("button"));
        assert!(!learn(&mut native, "+appearance s:look color-scheme=dark"));
        assert!(!learn(&mut native, "@appearance s:look look=byo"));
        assert!(!learn(&mut native, "+view a:x types=button"));
        assert!(!native.has("button"));
    }

    #[test]
    fn what_a_backend_has() {
        let mut native = Native::default();
        let widgets = "+native-widgets host:w types=\"button  switch\"";
        assert!(learn(&mut native, widgets));
        assert!(native.has("button") && native.has("switch") && !native.has("slider"));
        assert!(!learn(&mut native, widgets), "the same again");
        assert!(!learn(&mut native, "@native-widgets host:w other=1"));
        assert!(learn(&mut native, "@native-widgets host:w types=slider"));
        assert!(!native.has("button") && native.has("slider"));
        assert!(learn(&mut native, "@native-widgets host:w ~types"));
        assert!(!native.has("slider"));
        assert!(learn(&mut native, widgets));
        assert!(learn(&mut native, "-native-widgets host:w"));
        assert!(!native.has("button"));
    }

    #[test]
    fn people_can_want_our_look() {
        let mut native = Native::default();
        learn(&mut native, "+native-widgets host:w types=button");
        assert!(learn(&mut native, "@appearance s:look look=byo"));
        assert!(!native.has("button"));
        assert!(!learn(&mut native, "@appearance s:look color-scheme=dark"));
        assert!(!native.has("button"));
        assert!(learn(&mut native, "@appearance s:look ~look"));
        assert!(native.has("button"));
        assert!(learn(&mut native, "+appearance s:look look=byo"));
        // What isn't there any more is as usual.
        assert!(learn(&mut native, "+appearance s:look color-scheme=dark"));
        assert!(native.has("button"));
        assert!(!learn(&mut native, "+appearance s:look look=native"));
    }

    #[test]
    fn several_have_to_agree() {
        let mut native = Native::default();
        learn(&mut native, "+native-widgets a:w types=\"button switch\"");
        assert!(learn(
            &mut native,
            "+native-widgets b:w types=\"button slider\""
        ));
        assert!(native.has("button") && !native.has("switch") && !native.has("slider"));
        assert!(learn(&mut native, "-native-widgets b:w"));
        assert!(native.has("switch"));
    }
}
