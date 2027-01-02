//! What can be undone: each change of a setting, with what it was before. Changes that belong together are one step.
//!
//! Nothing in here talks to anyone. Others say what has changed, and do what comes out of [`Undo::take`].

use byo_kit::tr_later;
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

const THEME: &str = tr_later!("Theme");
const ACCESSIBILITY: &str = tr_later!("Accessibility");

/// More than one that was changed in one go
pub const SEVERAL: &str = tr_later!("Settings");

/// The IDs of `setting` objects without `set-`, and what they are called in “Undo Change of …”
#[rustfmt::skip]
const LABELS: [(&str, &str); 224] = [
    ("appearance-theme", THEME),
    ("appearance-theme-accent", tr_later!("Accent Color")),
    ("appearance-accent", tr_later!("Accent Color")),
    ("appearance-color-scheme", tr_later!("Appearance")),
    ("appearance-text-scale", tr_later!("Text Size")),
    ("appearance-text-smoothing", tr_later!("Text Smoothing")),
    ("appearance-text-contrast", tr_later!("Text Contrast")),
    ("appearance-text-sharpness", tr_later!("Text Sharpness")),
    ("appearance-icon-theme", tr_later!("App and File Icons")),
    ("appearance-symbol-theme", tr_later!("Toolbar Icons")),
    ("appearance-app-icon-shape", tr_later!("App Icon Shape")),
    ("appearance-app-icon-background", tr_later!("App Icon Background")),
    ("appearance-app-icon-shading", tr_later!("App Icon Shading")),
    ("widgets-live-icons", tr_later!("Live App Icons")),
    // Translators: The small numbers at the icons of apps
    ("apps-badges", tr_later!("Badges")),
    // Translators: The small numbers at the icons of apps
    ("apps-without-badge", tr_later!("Badges")),
    ("background-enabled", tr_later!("Background Refresh")),
    ("background-without", tr_later!("Background Refresh")),
    ("appearance-icon-colors", tr_later!("Toolbar Icon Colors")),
    ("appearance-app-accents", tr_later!("App Accent Colors")),
    ("appearance-contrast", tr_later!("Contrast")),
    ("appearance-reduced-motion", tr_later!("Reduced Motion")),
    (
        "appearance-differentiate-without-color",
        tr_later!("Differentiate Without Color"),
    ),
    ("appearance-pointer-size", tr_later!("Pointer Size")),
    ("appearance-pointer-color", tr_later!("Pointer Color")),
    ("appearance-pointer-shake", tr_later!("Shake to Locate")),
    ("appearance-pointer-theme", tr_later!("Pointers")),
    ("appearance-scroll-bars", tr_later!("Scroll Bars")),
    ("appearance-scroll-bar-side", tr_later!("Scroll Bar Position")),
    ("appearance-overscroll", tr_later!("Overscroll")),
    ("appearance-titlebars", tr_later!("Title Bars")),
    ("appearance-toolbar-look", tr_later!("Toolbar Style")),
    ("appearance-window-animation", tr_later!("Window Animations")),
    ("appearance-window-drag", tr_later!("Moving Windows")),
    ("appearance-window-zoom", tr_later!("Maximize Button")),
    ("appearance-window-buttons", tr_later!("Button Position")),
    ("appearance-sheet-look", tr_later!("Dialogs")),
    ("appearance-menu-bar", tr_later!("App Menus")),
    ("appearance-menu-bar-style", tr_later!("App Menu Style")),
    ("appearance-panel-look", tr_later!("Clock Position")),
    ("appearance-dock-look", tr_later!("Dock Style")),
    ("appearance-launcher-look", tr_later!("All Apps Style")),
    ("appearance-dock-side", tr_later!("Dock Position")),
    ("appearance-desktop-look", tr_later!("Desktop Background")),
    ("appearance-device", tr_later!("Device")),
    ("desktop-wallpaper", tr_later!("Wallpaper")),
    ("desktop-wallpaper-dark", tr_later!("Wallpaper")),
    ("desktop-fit", tr_later!("Wallpaper Scaling")),
    ("desktop-color", tr_later!("Desktop Color")),
    ("desktop-icons", tr_later!("Files on the Desktop")),
    ("desktop-icon-size", tr_later!("Icon Size")),
    ("desktop-sort", tr_later!("Sort Order")),
    ("desktop-descending", tr_later!("Sort Order")),
    ("desktop-stacks", tr_later!("Stacks")),
    ("desktop-stack-by", tr_later!("Stacks")),
    ("wallpapers-source", tr_later!("Wallpaper Source")),
    ("wallpapers-topic", tr_later!("Wallpaper Topic")),
    ("wallpapers-change", tr_later!("Wallpaper Interval")),
    ("wallpapers-dark", tr_later!("Wallpaper")),
    ("wallpapers-per-screen", tr_later!("Wallpaper")),
    ("display-scale", tr_later!("Scale")),
    ("display-rendering", tr_later!("Fractional Scaling")),
    ("display-renderer", tr_later!("Rendering")),
    ("display-colors", tr_later!("Limit Colors")),
    ("display-pixel-size", tr_later!("Pixel Size")),
    ("display-hdr", tr_later!("High Dynamic Range")),
    ("display-screens", tr_later!("Displays")),
    ("dock-position", tr_later!("Dock Position")),
    ("dock-autohide", tr_later!("Dock Hiding")),
    // Translators: In “Undo Change of Minimizing”: where minimized windows go
    ("dock-minimize-into-app", tr_later!("Minimizing")),
    ("dock-background", tr_later!("Dock Background")),
    ("dock-style", tr_later!("Dock Style")),
    ("dock-taskbar-pinned", tr_later!("Apps in Taskbar")),
    ("dock-taskbar-group", tr_later!("Window Groups")),
    ("dock-previews", tr_later!("Window Previews")),
    ("launcher-style", tr_later!("All Apps Style")),
    ("launcher-on-desktop", tr_later!("Apps on the Desktop")),
    ("launcher-pinned", tr_later!("Pinned Apps")),
    ("dock-apps", tr_later!("Apps in Dock")),
    ("panel-tray-icons", tr_later!("Menu Bar Icons")),
    ("panel-tray-order", tr_later!("Menu Bar Icons")),
    ("panel-hide", tr_later!("Menu Bar Hiding")),
    ("panel-logo", tr_later!("Logo Color")),
    ("panel-do-not-disturb", tr_later!("Do Not Disturb")),
    ("panel-clock-weekday", tr_later!("Clock")),
    ("panel-clock-date", tr_later!("Clock")),
    ("panel-clock-seconds", tr_later!("Clock")),
    ("region-locale", tr_later!("Region")),
    ("region-language", tr_later!("Language")),
    ("appearance-second-language", tr_later!("Second Language")),
    ("appearance-second-language-for", tr_later!("Second Language")),
    ("region-vertical", tr_later!("Vertical Layout")),
    ("region-short-date", tr_later!("Short Dates")),
    ("region-numbers", tr_later!("Numbers")),
    ("region-digits", tr_later!("Digits")),
    ("region-currency", tr_later!("Currency")),
    ("region-clock", tr_later!("Time Format")),
    ("region-date", tr_later!("Date Format")),
    ("region-temperature", tr_later!("Temperature Unit")),
    ("region-units", tr_later!("Measurement Units")),
    ("calendar-week-starts-on", tr_later!("First Day of the Week")),
    // Translators: Whether apps on a phone have a row of tabs at the bottom
    ("sidebars-navigation-tabs", tr_later!("Tabs")),
    ("home-pages", tr_later!("Home Screen")),
    ("home-dock-size", tr_later!("Apps in Dock")),
    ("controllers-show", tr_later!("On-Screen Controller")),
    ("controllers-place", tr_later!("Controller Position")),
    ("controllers-size", tr_later!("Controller Size")),
    ("controllers-opacity", tr_later!("Controller Opacity")),
    ("controllers-labels", tr_later!("Button Labels")),
    ("controllers-rest", tr_later!("Stick Dead Zone")),
    ("controllers-swap-confirm", tr_later!("Confirm Button")),
    ("controllers-navigate", tr_later!("Controller Navigation")),
    ("controllers-rumble", tr_later!("Controller Vibration")),
    ("controllers-speed", tr_later!("Scrolling Speed")),
    ("controllers-left-stick", tr_later!("Left Stick")),
    ("controllers-pointer-speed", tr_later!("Pointer Speed")),
    ("controllers-others", tr_later!("Controllers in Other Apps")),
    ("controllers-changes", tr_later!("Controller Buttons")),
    ("keyboard-show", tr_later!("On-Screen Keyboard")),
    ("keyboard-layouts", tr_later!("Keyboard Layouts")),
    ("keyboard-size", tr_later!("Key Size")),
    ("keyboard-capitals", tr_later!("Auto-Capitalization")),
    ("keyboard-full-stops", tr_later!("Period Shortcut")),
    ("keyboard-previews", tr_later!("Character Previews")),
    ("keyboard-panel", tr_later!("Keyboard Panel")),
    ("keyboard-suggestions", tr_later!("Suggestions")),
    ("keyboard-corrections", tr_later!("Auto-Correction")),
    ("keyboard-learn", tr_later!("Learning Words")),
    ("keyboard-never", tr_later!("Removed Suggestions")),
    ("keyboard-emoji-suggestions", tr_later!("Emoji Suggestions")),
    ("keyboard-multilingual", tr_later!("Combining Languages")),
    ("keyboard-swipe", tr_later!("Slide to Type")),
    ("keyboard-phrases", tr_later!("Suggest Phrases")),
    ("keyboard-smart-punctuation", tr_later!("Smart Punctuation")),
    ("keyboard-number-row", tr_later!("Number Row")),
    ("keyboard-modifiers", tr_later!("Modifier Keys")),
    ("keyboard-arrows", tr_later!("Arrow Keys")),
    ("keyboard-number-pad", tr_later!("Number Keyboard")),
    ("keyboard-dictation-key", tr_later!("Dictation Key")),
    ("keyboard-writing-tools", tr_later!("Writing Tools Key")),
    ("keyboard-trackpad", tr_later!("Trackpad")),
    ("keyboard-pads", tr_later!("Keyboard Layouts")),
    ("keyboard-pad-typing", tr_later!("Typing with 9 Keys")),
    ("keyboard-place", tr_later!("Keyboard Position")),
    ("keyboard-place-sideways", tr_later!("Keyboard Position")),
    ("keyboard-haptics", tr_later!("Vibration")),
    ("keyboard-sounds", tr_later!("Key Clicks")),
    ("keyboard-large-keys", tr_later!("Additional Keys")),
    ("keyboard-panel-place", tr_later!("Panel Position")),
    ("keyboard-panel-keys", tr_later!("Additional Panel Keys")),
    ("keyboard-panel-trackpad", tr_later!("Panel Trackpad")),
    ("keyboard-stickers", tr_later!("Stickers")),
    ("keyboard-function-keys", tr_later!("Function Keys")),
    ("keys-style", tr_later!("Keyboard Shortcuts")),
    ("keys-text-editing", tr_later!("Text Editing")),
    ("keys-keyboard-navigation", tr_later!("Keyboard Navigation")),
    ("shelf-show", tr_later!("Shelf")),
    ("shelf-side", tr_later!("Shelf Position")),
    ("windows-buttons", tr_later!("Button Position")),
    ("windows-handle", tr_later!("Gesture Bar")),
    ("windows-spaces", tr_later!("Workspaces")),
    ("windows-corner-top-left", tr_later!("Hot Corners")),
    ("windows-corner-top-right", tr_later!("Hot Corners")),
    ("windows-corner-bottom-left", tr_later!("Hot Corners")),
    ("windows-corner-bottom-right", tr_later!("Hot Corners")),
    ("text-spelling", tr_later!("Spelling")),
    ("dictation-enabled", tr_later!("Dictation")),
    ("dictation-shortcut", tr_later!("Dictation Shortcut")),
    ("dictation-language", tr_later!("Dictation Language")),
    ("dictation-engine", tr_later!("Speech Recognition")),
    ("dictation-model", tr_later!("Recognition Model")),
    ("dictation-live-model", tr_later!("Recognition Model")),
    ("dictation-address", tr_later!("Dictation Server")),
    ("speech-voice", tr_later!("Voice")),
    ("speech-rate", tr_later!("Speaking Rate")),
    ("speech-controls", tr_later!("Speech Controls")),
    ("files-open-archives", tr_later!("Opening Archives")),
    ("search-content", tr_later!("noun", "Search")),
    ("search-devices", tr_later!("Search Your Other Devices")),
    ("search-pause", tr_later!("Pause Indexing")),
    ("screensaver-saver", tr_later!("Screen Saver")),
    ("screensaver-after", tr_later!("Screen Saver Time")),
    ("screensaver-text", tr_later!("Screen Saver Message")),
    ("screensaver-folder", tr_later!("Screen Saver Folder")),
    ("screensaver-options", tr_later!("Screen Saver Options")),
    ("screensaver-display-off", tr_later!("Display Off Time")),
    ("screensaver-sleep-power", tr_later!("Sleep Time")),
    ("screensaver-sleep-battery", tr_later!("Sleep Time")),
    ("lock-after", tr_later!("Lock Time")),
    ("lock-sleep", tr_later!("Lock Before Sleep")),
    ("passwords-lock-after", tr_later!("Password Lock Time")),
    ("capture-save-to", tr_later!("Screenshot Location")),
    ("capture-pointer", tr_later!("Pointer in Screenshots")),
    ("capture-thumbnail", tr_later!("Floating Thumbnail")),
    ("capture-shadow", tr_later!("Window Shadows")),
    ("capture-computer-sound", tr_later!("Computer Audio")),
    ("capture-pictures-per-second", tr_later!("Frame Rate")),
    ("clipboard-history", tr_later!("Clipboard History")),
    ("clipboard-paste", tr_later!("Clipboard History")),
    ("clipboard-count", tr_later!("Clipboard History")),
    ("clipboard-days", tr_later!("Clipboard History")),
    ("clipboard-pictures", tr_later!("Clipboard History")),
    ("clipboard-save", tr_later!("Clipboard History")),
    ("clipboard-share-with-host", tr_later!("Clipboard Sharing")),
    ("devices-one-pointer", tr_later!("Keyboard and Pointer")),
    ("together-clipboard", tr_later!("Shared Clipboard")),
    ("together-notifications", tr_later!("Show Notifications on My Other Devices")),
    ("together-players", tr_later!("Media Controls")),
    ("together-continue", tr_later!("Continue on Other Devices")),
    ("together-printers", tr_later!("Printers")),
    // Those of `typing.rs` and `writing.rs`
    ("input-sources", tr_later!("Languages")),
    ("input-predictions", tr_later!("Suggestions")),
    ("input-wide-space", tr_later!("Full-Width Spaces")),
    ("input-shift-switches", tr_later!("Switching with Shift")),
    ("input-wide-punctuation", tr_later!("Chinese Punctuation")),
    ("input-similar-sounds", tr_later!("Fuzzy Pinyin")),
    // Translators: In “Undo Change of Learning”: whether input methods learn from what someone chooses
    ("input-learn", tr_later!("Learning")),
    ("write-provider", tr_later!("Provider")),
    ("write-model", tr_later!("AI", "Model")),
    // Translators: How long a language model thinks before it answers
    ("write-effort", tr_later!("Effort")),
    ("write-address", tr_later!("Address")),
    ("write-languages", tr_later!("Languages")),
    ("appearance-colors", tr_later!("Color Scheme")),
    // Translators: In “Undo Change of Hidden Images”: images that someone doesn’t want to see
    ("appearance-phobias", tr_later!("Hidden Images")),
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
    if name.starts_with("accessibility-") {
        return ACCESSIBILITY;
    }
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
