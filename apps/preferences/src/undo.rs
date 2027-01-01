//! What can be undone: each change of a setting, with what it was before. Changes that belong together are one step.
//!
//! Nothing in here talks to anyone. Others say what has changed, and do what comes out of [`Undo::take`].

use std::time::Duration;

/// Changes of the same setting that come faster than this are one step, such as while someone drags a slider.
const PAUSE: Duration = Duration::from_secs(1);

/// How many steps are kept
const MOST: usize = 100;

/// What a setting is set to in the file
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub text: String,
    /// Its type, if that is known
    pub kind: Option<String>,
}

impl Value {
    pub fn new(text: &str) -> Self {
        let text = text.to_owned();
        Self { text, kind: None }
    }

    pub fn of_kind(text: &str, kind: &str) -> Self {
        let kind = Some(kind.to_owned());
        Self {
            kind,
            ..Self::new(text)
        }
    }
}

/// A `setting` object, and what it was set to before and after. `None` is if there is nothing in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: String,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

/// Whether two mean the same. `1` and `1.0` do, and lists have no empty lines.
pub fn is_same(a: Option<&Value>, b: Option<&Value>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_none() && b.is_none();
    };
    let number = |v: &Value| v.text.parse::<f64>().ok();
    let lines = |v: &Value| -> Vec<String> {
        let lines = v.text.lines().filter(|l| !l.is_empty());
        lines.map(str::to_owned).collect()
    };
    a.text == b.text || number(a).is_some_and(|n| Some(n) == number(b)) || lines(a) == lines(b)
}

struct Step {
    changes: Vec<Change>,
    /// Those with the same one belong together, however long that takes.
    group: Option<u32>,
    /// When the last change was
    at: Duration,
}

impl Step {
    fn has_same_settings(&self, changes: &[Change]) -> bool {
        self.changes.len() == changes.len()
            && changes
                .iter()
                .all(|c| self.changes.iter().any(|o| o.id == c.id))
    }

    /// Whether nobody else has changed any of it since then
    fn fits(&self, is_undo: bool, now: &dyn Fn(&str) -> Option<Value>) -> bool {
        self.changes.iter().all(|change| {
            let expected = if is_undo { &change.new } else { &change.old };
            is_same(now(&change.id).as_ref(), expected.as_ref())
        })
    }

    /// What it has changed, for people
    fn label(&self) -> &'static str {
        let mut labels = self.changes.iter().map(|c| label(&c.id));
        if labels.clone().any(|l| l == THEME) {
            return THEME;
        }
        let first = labels.next().unwrap_or(SEVERAL);
        let is_one = self.group.is_none() || labels.all(|l| l == first);
        if is_one { first } else { SEVERAL }
    }
}

#[derive(Default)]
pub struct Undo {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Undo {
    /// Something was changed at the time `now`. Steps with the same `group` are one.
    pub fn push(&mut self, changes: Vec<Change>, group: Option<u32>, now: Duration) {
        if changes.is_empty() {
            return;
        }
        // What was undone in between isn't part of it.
        let is_next = self.undone.is_empty();
        self.undone.clear();
        let last = self.done.last_mut().filter(|last| {
            is_next
                && last.group == group
                && (group.is_some()
                    || (last.has_same_settings(&changes) && now.saturating_sub(last.at) < PAUSE))
        });
        let Some(last) = last else {
            self.done.push(Step {
                changes: Vec::new(),
                group,
                at: now,
            });
            if self.done.len() > MOST {
                self.done.remove(0);
            }
            return self.add(changes, now);
        };
        last.at = now;
        self.add(changes, now);
    }

    /// Add to the last step. If everything is as it was before that, there is nothing to undo.
    fn add(&mut self, changes: Vec<Change>, now: Duration) {
        let Some(last) = self.done.last_mut() else {
            return;
        };
        last.at = now;
        for change in changes {
            match last.changes.iter_mut().find(|c| c.id == change.id) {
                Some(old) => old.new = change.new,
                None => last.changes.push(change),
            }
        }
        last.changes
            .retain(|c| !is_same(c.old.as_ref(), c.new.as_ref()));
        if last.changes.is_empty() {
            self.done.pop();
        }
    }

    /// What the next step is about, for the menu. `now` says what a setting is set to.
    pub fn name(&self, is_undo: bool, now: &dyn Fn(&str) -> Option<Value>) -> Option<&'static str> {
        let steps = if is_undo { &self.done } else { &self.undone };
        let step = steps.iter().rev().find(|s| s.fits(is_undo, now))?;
        Some(step.label())
    }

    /// Undo or redo a step: the settings, and what they should be set to. Steps with something that others have
    /// changed since then are dropped.
    pub fn take(
        &mut self,
        is_undo: bool,
        now: &dyn Fn(&str) -> Option<Value>,
    ) -> Option<Vec<(String, Option<Value>)>> {
        let (from, to) = match is_undo {
            true => (&mut self.done, &mut self.undone),
            false => (&mut self.undone, &mut self.done),
        };
        while let Some(step) = from.pop() {
            if !step.fits(is_undo, now) {
                continue;
            }
            let wanted = step.changes.iter().map(|change| {
                let value = if is_undo { &change.old } else { &change.new };
                (change.id.clone(), value.clone())
            });
            let wanted = wanted.collect();
            to.push(step);
            return Some(wanted);
        }
        None
    }
}

// -- What they are called ------------------------------------------------------------------------

const THEME: &str = "Theme";

/// More than one that was changed in one go
pub const SEVERAL: &str = "Settings";

/// The IDs of `setting` objects without `set-`, and what they are called in “Undo Change of …”
#[rustfmt::skip]
const LABELS: [(&str, &str); 209] = [
    ("appearance-theme", THEME),
    ("appearance-theme-accent", "Accent Color"),
    ("appearance-accent", "Accent Color"),
    ("appearance-color-scheme", "Appearance"),
    ("appearance-text-scale", "Text Size"),
    ("appearance-text-smoothing", "Text Smoothing"),
    ("appearance-icon-theme", "App and File Icons"),
    ("appearance-symbol-theme", "Toolbar Icons"),
    ("appearance-app-icon-shape", "App Icon Shape"),
    ("appearance-app-icon-background", "App Icon Background"),
    ("appearance-app-icon-shading", "App Icon Shading"),
    ("widgets-live-icons", "Live App Icons"),
    ("apps-badges", "Badges"),
    ("apps-without-badge", "Badges"),
    ("background-enabled", "Background Refresh"),
    ("background-without", "Background Refresh"),
    ("appearance-icon-colors", "Toolbar Icon Colors"),
    ("appearance-app-accents", "App Accent Colors"),
    ("appearance-contrast", "Contrast"),
    ("appearance-reduced-motion", "Reduced Motion"),
    ("appearance-pointer-size", "Pointer Size"),
    ("appearance-pointer-color", "Pointer Color"),
    ("appearance-pointer-shake", "Shake to Locate"),
    ("appearance-pointer-theme", "Pointers"),
    ("appearance-scroll-bars", "Scroll Bars"),
    ("appearance-scroll-bar-side", "Scroll Bar Position"),
    ("appearance-overscroll", "Overscroll"),
    ("appearance-titlebars", "Title Bars"),
    ("appearance-toolbar-look", "Toolbar Style"),
    ("appearance-window-animation", "Window Animations"),
    ("appearance-window-drag", "Moving Windows"),
    ("appearance-window-zoom", "Maximize Button"),
    ("appearance-window-buttons", "Button Position"),
    ("appearance-sheet-look", "Dialogs"),
    ("appearance-menu-bar", "App Menus"),
    ("appearance-menu-bar-style", "App Menu Style"),
    ("appearance-panel-look", "Clock Position"),
    ("appearance-dock-look", "Dock Style"),
    ("appearance-launcher-look", "All Apps Style"),
    ("appearance-dock-side", "Dock Position"),
    ("appearance-desktop-look", "Desktop Background"),
    ("appearance-device", "Device"),
    ("desktop-wallpaper", "Wallpaper"),
    ("desktop-wallpaper-dark", "Wallpaper"),
    ("desktop-fit", "Wallpaper Scaling"),
    ("desktop-color", "Desktop Color"),
    ("desktop-icons", "Files on the Desktop"),
    ("desktop-icon-size", "Icon Size"),
    ("desktop-sort", "Sort Order"),
    ("desktop-descending", "Sort Order"),
    ("desktop-stacks", "Stacks"),
    ("desktop-stack-by", "Stacks"),
    ("wallpapers-source", "Wallpaper Source"),
    ("wallpapers-topic", "Wallpaper Topic"),
    ("wallpapers-change", "Wallpaper Interval"),
    ("wallpapers-dark", "Wallpaper"),
    ("wallpapers-per-screen", "Wallpaper"),
    ("display-scale", "Scale"),
    ("display-rendering", "Fractional Scaling"),
    ("display-renderer", "Rendering"),
    ("display-colors", "Limit Colors"),
    ("display-pixel-size", "Pixel Size"),
    ("display-hdr", "High Dynamic Range"),
    ("display-screens", "Displays"),
    ("dock-position", "Dock Position"),
    ("dock-autohide", "Dock Hiding"),
    ("dock-minimize-into-app", "Minimizing"),
    ("dock-background", "Dock Background"),
    ("dock-style", "Dock Style"),
    ("dock-taskbar-pinned", "Apps in Taskbar"),
    ("dock-taskbar-group", "Window Groups"),
    ("dock-previews", "Window Previews"),
    ("launcher-style", "All Apps Style"),
    ("launcher-on-desktop", "Apps on the Desktop"),
    ("launcher-pinned", "Pinned Apps"),
    ("dock-apps", "Apps in Dock"),
    ("panel-tray-icons", "Menu Bar Icons"),
    ("panel-tray-order", "Menu Bar Icons"),
    ("panel-hide", "Menu Bar Hiding"),
    ("panel-logo", "Logo Color"),
    ("panel-do-not-disturb", "Do Not Disturb"),
    ("panel-clock-weekday", "Clock"),
    ("panel-clock-date", "Clock"),
    ("panel-clock-seconds", "Clock"),
    ("region-locale", "Region"),
    ("region-clock", "Time Format"),
    ("region-date", "Date Format"),
    ("region-temperature", "Temperature Unit"),
    ("region-units", "Measurement Units"),
    ("calendar-week-starts-on", "First Day of the Week"),
    ("sidebars-navigation-tabs", "Tabs"),
    ("home-pages", "Home Screen"),
    ("home-dock-size", "Apps in Dock"),
    ("controllers-show", "On-Screen Controller"),
    ("controllers-place", "Controller Position"),
    ("controllers-size", "Controller Size"),
    ("controllers-opacity", "Controller Opacity"),
    ("controllers-labels", "Button Labels"),
    ("controllers-rest", "Stick Dead Zone"),
    ("controllers-swap-confirm", "Confirm Button"),
    ("controllers-navigate", "Controller Navigation"),
    ("controllers-rumble", "Controller Vibration"),
    ("controllers-speed", "Scrolling Speed"),
    ("controllers-others", "Controllers in Other Apps"),
    ("controllers-changes", "Controller Buttons"),
    ("keyboard-show", "On-Screen Keyboard"),
    ("keyboard-layouts", "Keyboard Layouts"),
    ("keyboard-size", "Key Size"),
    ("keyboard-capitals", "Auto-Capitalization"),
    ("keyboard-full-stops", "Period Shortcut"),
    ("keyboard-previews", "Character Previews"),
    ("keyboard-panel", "Keyboard Panel"),
    ("keyboard-suggestions", "Suggestions"),
    ("keyboard-corrections", "Auto-Correction"),
    ("keyboard-learn", "Learning Words"),
    ("keyboard-never", "Removed Suggestions"),
    ("keyboard-emoji-suggestions", "Emoji Suggestions"),
    ("keyboard-multilingual", "Combining Languages"),
    ("keyboard-swipe", "Slide to Type"),
    ("keyboard-phrases", "Suggest Phrases"),
    ("keyboard-smart-punctuation", "Smart Punctuation"),
    ("keyboard-number-row", "Number Row"),
    ("keyboard-modifiers", "Modifier Keys"),
    ("keyboard-arrows", "Arrow Keys"),
    ("keyboard-number-pad", "Number Keyboard"),
    ("keyboard-dictation-key", "Dictation Key"),
    ("keyboard-writing-tools", "Writing Tools Key"),
    ("keyboard-trackpad", "Trackpad"),
    ("keyboard-pads", "Keyboard Layouts"),
    ("keyboard-pad-typing", "Typing with 9 Keys"),
    ("keyboard-place", "Keyboard Position"),
    ("keyboard-place-sideways", "Keyboard Position"),
    ("keyboard-haptics", "Vibration"),
    ("keyboard-sounds", "Key Clicks"),
    ("keyboard-large-keys", "Additional Keys"),
    ("keyboard-panel-place", "Panel Position"),
    ("keyboard-panel-keys", "Additional Panel Keys"),
    ("keyboard-panel-trackpad", "Panel Trackpad"),
    ("keyboard-stickers", "Stickers"),
    ("keyboard-function-keys", "Function Keys"),
    ("keys-style", "Keyboard Shortcuts"),
    ("keys-text-editing", "Text Editing"),
    ("keys-keyboard-navigation", "Keyboard Navigation"),
    ("shelf-show", "Shelf"),
    ("shelf-side", "Shelf Position"),
    ("windows-buttons", "Button Position"),
    ("windows-handle", "Gesture Bar"),
    ("windows-spaces", "Workspaces"),
    ("windows-corner-top-left", "Hot Corners"),
    ("windows-corner-top-right", "Hot Corners"),
    ("windows-corner-bottom-left", "Hot Corners"),
    ("windows-corner-bottom-right", "Hot Corners"),
    ("text-spelling", "Spelling"),
    ("dictation-enabled", "Dictation"),
    ("dictation-shortcut", "Dictation Shortcut"),
    ("dictation-language", "Dictation Language"),
    ("dictation-engine", "Speech Recognition"),
    ("dictation-model", "Recognition Model"),
    ("dictation-live-model", "Recognition Model"),
    ("dictation-address", "Dictation Server"),
    ("speech-voice", "Voice"),
    ("speech-rate", "Speaking Rate"),
    ("speech-controls", "Speech Controls"),
    ("files-open-archives", "Opening Archives"),
    ("search-content", "Search"),
    ("search-devices", "Search Your Other Devices"),
    ("search-pause", "Pause Indexing"),
    ("screensaver-saver", "Screen Saver"),
    ("screensaver-after", "Screen Saver Time"),
    ("screensaver-text", "Screen Saver Message"),
    ("screensaver-folder", "Screen Saver Folder"),
    ("screensaver-display-off", "Display Off Time"),
    ("screensaver-sleep-power", "Sleep Time"),
    ("screensaver-sleep-battery", "Sleep Time"),
    ("lock-after", "Lock Time"),
    ("lock-sleep", "Lock Before Sleep"),
    ("passwords-lock-after", "Password Lock Time"),
    ("capture-save-to", "Screenshot Location"),
    ("capture-pointer", "Pointer in Screenshots"),
    ("capture-thumbnail", "Floating Thumbnail"),
    ("capture-shadow", "Window Shadows"),
    ("capture-computer-sound", "Computer Audio"),
    ("capture-pictures-per-second", "Frame Rate"),
    ("clipboard-history", "Clipboard History"),
    ("clipboard-paste", "Clipboard History"),
    ("clipboard-count", "Clipboard History"),
    ("clipboard-days", "Clipboard History"),
    ("clipboard-pictures", "Clipboard History"),
    ("clipboard-save", "Clipboard History"),
    ("clipboard-share-with-host", "Clipboard Sharing"),
    ("devices-one-pointer", "Keyboard and Pointer"),
    ("together-clipboard", "Shared Clipboard"),
    ("together-notifications", "Show Notifications on My Other Devices"),
    ("together-players", "Media Controls"),
    ("together-continue", "Continue on Other Devices"),
    ("together-printers", "Printers"),
    // Those of `typing.rs` and `writing.rs`
    ("input-sources", "Languages"),
    ("input-predictions", "Suggestions"),
    ("input-wide-space", "Full-Width Spaces"),
    ("input-shift-switches", "Switching with Shift"),
    ("input-wide-punctuation", "Chinese Punctuation"),
    ("input-similar-sounds", "Fuzzy Pinyin"),
    ("input-learn", "Learning"),
    ("write-provider", "Provider"),
    ("write-model", "Model"),
    ("write-effort", "Effort"),
    ("write-address", "Address"),
    ("write-languages", "Languages"),
    ("appearance-colors", "Color Scheme"),
];

/// What a `setting` object is about, by its ID
pub fn label(id: &str) -> &'static str {
    let name = id.strip_prefix("set-").unwrap_or(id);
    // There is one for each theme.
    let is_colors = ["appearance-colors-", "appearance-saved-colors-"];
    let name = match is_colors.iter().any(|start| name.starts_with(start)) {
        true => "appearance-colors",
        false => name,
    };
    let found = LABELS.iter().find(|(n, _)| *n == name);
    found.map_or(SEVERAL, |(_, label)| label)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// What is in the files, which others can change, too
    #[derive(Default)]
    struct Files(BTreeMap<String, Value>);

    impl Files {
        fn now(&self) -> impl Fn(&str) -> Option<Value> + '_ {
            |id| self.0.get(id).cloned()
        }

        fn put(&mut self, id: &str, new: Option<Value>) {
            match new {
                Some(new) => drop(self.0.insert(id.to_owned(), new)),
                None => drop(self.0.remove(id)),
            }
        }

        fn change(&mut self, id: &str, new: &str) -> Change {
            let (old, new) = (self.now()(id), Some(Value::new(new)));
            self.put(id, new.clone());
            Change {
                id: id.to_owned(),
                old,
                new,
            }
        }

        fn step(&mut self, undo: &mut Undo, is_undo: bool) -> bool {
            let found = undo.take(is_undo, &self.now());
            let is_there = found.is_some();
            for (id, value) in found.into_iter().flatten() {
                self.put(&id, value);
            }
            is_there
        }

        fn text(&self, id: &str) -> &str {
            self.0.get(id).map_or("", |v| v.text.as_str())
        }
    }

    const SIZE: &str = "set-display-scale";
    const SIDE: &str = "set-dock-position";

    fn after(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn there_and_back() {
        let (mut files, mut undo) = (Files::default(), Undo::default());
        undo.push(vec![files.change(SIDE, "left")], None, after(0));
        undo.push(vec![files.change(SIDE, "right")], None, after(5));
        assert_eq!(undo.name(true, &files.now()), Some("Dock Position"));
        assert_eq!(undo.name(false, &files.now()), None);
        assert!(files.step(&mut undo, true));
        assert_eq!(files.text(SIDE), "left");
        assert!(files.step(&mut undo, true));
        // There was nothing in the file.
        assert!(files.0.is_empty());
        assert!(!files.step(&mut undo, true));
        assert_eq!(undo.name(false, &files.now()), Some("Dock Position"));
        assert!(files.step(&mut undo, false) && files.step(&mut undo, false));
        assert_eq!(files.text(SIDE), "right");
        // Something new takes the place of what was undone.
        files.step(&mut undo, true);
        undo.push(vec![files.change(SIDE, "top")], None, after(5));
        assert_eq!(undo.name(false, &files.now()), None);
        files.step(&mut undo, true);
        assert_eq!(files.text(SIDE), "left");
    }

    #[test]
    fn a_slider_is_one_step() {
        let (mut files, mut undo) = (Files::default(), Undo::default());
        undo.push(vec![files.change(SIZE, "1")], None, after(0));
        for i in 1..20 {
            let at = after(10) + Duration::from_millis(100 * i);
            let size = format!("1.{i}");
            undo.push(vec![files.change(SIZE, &size)], None, at);
        }
        assert!(files.step(&mut undo, true));
        assert_eq!(files.text(SIZE), "1");
        // Another setting isn't part of it, however fast that is.
        undo.push(vec![files.change(SIZE, "2")], None, after(20));
        undo.push(vec![files.change(SIDE, "left")], None, after(20));
        files.step(&mut undo, true);
        assert_eq!((files.text(SIDE), files.text(SIZE)), ("", "2"));
    }

    #[test]
    fn what_belongs_together_is_one_step() {
        let (mut files, mut undo) = (Files::default(), Undo::default());
        let theme = "set-appearance-theme";
        let bars = "set-appearance-scroll-bars";
        undo.push(vec![files.change(theme, "a")], Some(1), after(0));
        let both = vec![files.change(theme, "b"), files.change(bars, "always")];
        undo.push(both, Some(1), after(60));
        assert_eq!(undo.name(true, &files.now()), Some("Theme"));
        files.step(&mut undo, true);
        assert!(files.0.is_empty());
        // Back at the same one, there is nothing to undo.
        let mut undo = Undo::default();
        files.0.insert(theme.into(), Value::new("a"));
        undo.push(vec![files.change(theme, "b")], Some(2), after(70));
        undo.push(vec![files.change(theme, "a")], Some(2), after(80));
        assert_eq!(undo.name(true, &files.now()), None);
        // Without a theme, one can only say that there are several.
        let both = vec![files.change(bars, "always"), files.change(SIDE, "left")];
        undo.push(both, Some(3), after(90));
        assert_eq!(undo.name(true, &files.now()), Some(SEVERAL));
    }

    #[test]
    fn what_others_have_changed_stays() {
        let (mut files, mut undo) = (Files::default(), Undo::default());
        undo.push(vec![files.change(SIDE, "left")], None, after(0));
        undo.push(vec![files.change(SIZE, "2")], None, after(5));
        files.put(SIZE, Some(Value::new("3")));
        // The one before it still can be undone.
        assert_eq!(undo.name(true, &files.now()), Some("Dock Position"));
        assert!(files.step(&mut undo, true));
        assert_eq!((files.text(SIDE), files.text(SIZE)), ("", "3"));
        assert!(!files.step(&mut undo, true));
        files.put(SIDE, Some(Value::new("top")));
        assert!(!files.step(&mut undo, false));
        assert_eq!(files.text(SIDE), "top");
    }

    #[test]
    fn values_that_are_the_same() {
        let same = |a: &str, b: &str| is_same(Some(&Value::new(a)), Some(&Value::new(b)));
        assert!(same("1.0", "1") && same("a\n\nb", "a\nb") && same("", ""));
        assert!(!same("1", "2") && !same("a", "b") && !same("", "a"));
        assert!(is_same(None, None) && !is_same(None, Some(&Value::new(""))));
        assert_eq!(
            label("set-appearance-saved-colors-redmond-classic"),
            "Color Scheme"
        );
        assert_eq!(label("set-appearance-theme-accent"), "Accent Color");
    }
}
