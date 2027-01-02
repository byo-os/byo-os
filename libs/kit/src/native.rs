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

/// The same for panels that people could miss something in, such as crayons
const PANELS: &str = "panels";

#[derive(Debug, Clone, Default)]
pub struct Native {
    /// What each backend has, by the ID of its object
    backends: HashMap<String, HashSet<String>>,
    /// People want our look, whatever there is.
    is_off: bool,
    /// The same for what [`Self::has_panel`] is about
    are_panels_ours: bool,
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
        let old = (self.types(), self.is_there());
        match command {
            Command::Upsert { props, .. } if is_look => {
                self.is_off = get(props, LOOK) == Some(OURS);
                self.are_panels_ours = get(props, PANELS) == Some(OURS);
            }
            Command::Patch { props, .. } if is_look => {
                let is_ours = |name, old| match has(props, name) {
                    true => get(props, name) == Some(OURS),
                    false => old,
                };
                self.is_off = is_ours(LOOK, self.is_off);
                self.are_panels_ours = is_ours(PANELS, self.are_panels_ours);
            }
            Command::Destroy { .. } if is_look => {
                self.is_off = false;
                self.are_panels_ours = false;
            }
            _ if is_look => {}
            Command::Upsert { id, props, .. } => self.set(id, props),
            Command::Patch { id, props, .. } if has(props, "types") => self.set(id, props),
            Command::Destroy { id, .. } => {
                self.backends.remove(&**id);
            }
            _ => {}
        }
        (self.types(), self.is_there()) != old
    }

    fn set(&mut self, id: &str, props: &[Prop]) {
        let types = get(props, "types").unwrap_or_default();
        let types = types.split_whitespace().map(str::to_owned).collect();
        self.backends.insert(id.to_owned(), types);
    }

    /// Whether another platform draws everything, also with our look. It can't do all that our compositor can, see `ENGINE.md`.
    pub fn is_there(&self) -> bool {
        !self.backends.is_empty()
    }

    /// Whether to make a `native` object with this `widget` instead of drawing it
    pub fn has(&self, widget: &str) -> bool {
        // Each of them shows the same objects, so all have to know it.
        !self.is_off
            && !self.backends.is_empty()
            && self.backends.values().all(|types| types.contains(widget))
    }

    /// The same for something that one can't see, and that is there with our look, too, such as `player`
    pub fn can(&self, what: &str) -> bool {
        !self.backends.is_empty() && self.backends.values().all(|types| types.contains(what))
    }

    /// The same for a panel for colors or fonts. People can want ours everywhere, whatever else looks like the platform.
    pub fn has_panel(&self, widget: &str) -> bool {
        !self.are_panels_ours && self.has(widget)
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
    fn people_can_want_our_panels() {
        let mut native = Native::default();
        learn(
            &mut native,
            "+native-widgets host:w types=\"button color-dialog\"",
        );
        assert!(native.has_panel("color-dialog") && !native.has_panel("font-dialog"));
        learn(&mut native, "@appearance s:look panels=byo");
        assert!(!native.has_panel("color-dialog") && native.has("button"));
        learn(&mut native, "@appearance s:look ~panels");
        assert!(native.has_panel("color-dialog"));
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
