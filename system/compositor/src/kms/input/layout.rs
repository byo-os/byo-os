//! What keys mean in the layout that someone has chosen, with libxkbcommon, as in other desktops on Linux

use std::ffi::{CStr, CString, c_char};
use std::ptr::null_mut;

use xkbcommon_dl::{self as xkb, xkb_compose_status, xkb_key_direction, xkb_state_component};

/// The names that X11 has for it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub rules: String,
    pub model: String,
    /// One or more, such as `de,us`
    pub layout: String,
    pub variant: String,
    pub options: String,
}

/// A value in a file for shells, such as `XKBLAYOUT="de"`
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let of = |line: &'a str| {
        let (name, value) = line.trim().split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches(['"', '\'']))
    };
    text.lines().filter_map(of).next_back()
}

/// A value in the settings of X11, such as `Option "XkbLayout" "de"`
fn option<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let of = |line: &'a str| {
        let mut parts = line
            .trim()
            .strip_prefix("Option")?
            .split('"')
            .skip(1)
            .step_by(2);
        (parts.next()?.eq_ignore_ascii_case(key)).then(|| parts.next())?
    };
    text.lines().filter_map(of).next_back()
}

impl Names {
    /// What the variables say that libxkbcommon has for this, or else what was chosen when the system was installed
    pub fn of_system() -> Self {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        Self::find(var, read)
    }

    fn find(var: impl Fn(&str) -> String, read: impl Fn(&str) -> String) -> Self {
        let own = Self {
            rules: var("XKB_DEFAULT_RULES"),
            model: var("XKB_DEFAULT_MODEL"),
            layout: var("XKB_DEFAULT_LAYOUT"),
            variant: var("XKB_DEFAULT_VARIANT"),
            options: var("XKB_DEFAULT_OPTIONS"),
        };
        if !own.layout.is_empty() {
            return own;
        }
        // Debian and its relatives have the first one, and systemd the others.
        for path in ["/etc/default/keyboard", "/etc/vconsole.conf"] {
            let text = read(path);
            let of = |key: &str| value(&text, key).unwrap_or_default().to_owned();
            if !of("XKBLAYOUT").is_empty() {
                return Self {
                    model: of("XKBMODEL"),
                    layout: of("XKBLAYOUT"),
                    variant: of("XKBVARIANT"),
                    options: of("XKBOPTIONS"),
                    ..own
                };
            }
        }
        let text = read("/etc/X11/xorg.conf.d/00-keyboard.conf");
        let of = |key: &str| option(&text, key).unwrap_or_default().to_owned();
        Self {
            model: of("XkbModel"),
            layout: of("XkbLayout"),
            variant: of("XkbVariant"),
            options: of("XkbOptions"),
            ..own
        }
    }
}

/// What someone has pressed
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    /// As in `key` of events
    pub key: String,
    pub text: Option<String>,
}

/// Which of the lights are on
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lights {
    pub caps: bool,
    pub num: bool,
}

/// The keyboard of a seat: its layout, and which keys that change others are down
pub struct Layout {
    xkb: &'static xkb::XkbCommon,
    composing: Option<Composing>,
    context: *mut xkb::xkb_context,
    keymap: *mut xkb::xkb_keymap,
    state: *mut xkb::xkb_state,
}

/// Keys for accents, and the Compose key
struct Composing {
    xkb: &'static xkb::XkbCommonCompose,
    table: *mut xkb::xkb_compose_table,
    state: *mut xkb::xkb_compose_state,
}

impl Composing {
    fn new(context: *mut xkb::xkb_context) -> Option<Self> {
        let xkb = xkb::xkbcommon_compose_option()?;
        let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let locale = var("LC_ALL")
            .or_else(|| var("LC_CTYPE"))
            .or_else(|| var("LANG"));
        // In `C`, there are no letters with accents.
        let locale = locale.filter(|l| !matches!(&**l, "C" | "POSIX" | "C.UTF-8"));
        let locale = CString::new(locale.unwrap_or_else(|| "en_US.UTF-8".into())).ok()?;
        // SAFETY: The context is there, and the text is only read.
        unsafe {
            let table = (xkb.xkb_compose_table_new_from_locale)(
                context,
                locale.as_ptr(),
                xkb::xkb_compose_compile_flags::XKB_COMPOSE_COMPILE_NO_FLAGS,
            );
            if table.is_null() {
                return None;
            }
            let flags = xkb::xkb_compose_state_flags::XKB_COMPOSE_STATE_NO_FLAGS;
            let state = (xkb.xkb_compose_state_new)(table, flags);
            Some(Self { xkb, table, state })
        }
    }
}

impl Drop for Composing {
    fn drop(&mut self) {
        // SAFETY: Nobody else has them.
        unsafe {
            (self.xkb.xkb_compose_state_unref)(self.state);
            (self.xkb.xkb_compose_table_unref)(self.table);
        }
    }
}

/// Text that a function writes into memory, and says how long it is
fn text_of(write: impl Fn(*mut c_char, usize) -> i32) -> Option<String> {
    let mut bytes = [0_u8; 64];
    let length = write(bytes.as_mut_ptr().cast(), bytes.len());
    let length = usize::try_from(length)
        .ok()
        .filter(|l| (1..64).contains(l))?;
    Some(String::from_utf8_lossy(&bytes[..length]).into_owned())
}

/// Keys have larger numbers in X11 than in the kernel.
const OFFSET: u32 = 8;

impl Layout {
    pub fn new(names: &Names) -> Result<Self, String> {
        let xkb = xkb::xkbcommon_option().ok_or("there is no libxkbcommon.so.0")?;
        let text = |t: &str| CString::new(t).unwrap_or_default();
        let texts = [
            text(&names.rules),
            text(&names.model),
            text(&names.layout),
            text(&names.variant),
            text(&names.options),
        ];
        // Without one, it decides itself.
        let of = |i: usize| match texts[i].is_empty() {
            true => std::ptr::null(),
            false => texts[i].as_ptr(),
        };
        let all = xkb::xkb_rule_names {
            rules: of(0),
            model: of(1),
            layout: of(2),
            variant: of(3),
            options: of(4),
        };
        // SAFETY: The texts are there until the end, and each pointer is looked at before it is used.
        unsafe {
            let context = (xkb.xkb_context_new)(xkb::xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
            if context.is_null() {
                return Err("there is no data about keyboards (xkb-data)".to_owned());
            }
            let flags = xkb::xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS;
            let mut keymap = (xkb.xkb_keymap_new_from_names)(context, &all, flags);
            if keymap.is_null() {
                // Someone may have made a mistake in a file.
                keymap = (xkb.xkb_keymap_new_from_names)(context, std::ptr::null(), flags);
            }
            if keymap.is_null() {
                (xkb.xkb_context_unref)(context);
                return Err("there is no data about keyboards (xkb-data)".to_owned());
            }
            let state = (xkb.xkb_state_new)(keymap);
            Ok(Self {
                xkb,
                composing: Composing::new(context),
                context,
                keymap,
                state,
            })
        }
    }

    fn update(&mut self, number: u16, is_down: bool) {
        let direction = match is_down {
            true => xkb_key_direction::XKB_KEY_DOWN,
            false => xkb_key_direction::XKB_KEY_UP,
        };
        // SAFETY: The state is there as long as this.
        unsafe {
            (self.xkb.xkb_state_update_key)(self.state, u32::from(number) + OFFSET, direction);
        }
    }

    /// What a key says now, and what that is for later
    pub fn press(&mut self, number: u16) -> Meaning {
        let meaning = self.meaning(number, true);
        self.update(number, true);
        meaning
    }

    pub fn release(&mut self, number: u16) -> Meaning {
        let meaning = self.meaning(number, false);
        self.update(number, false);
        Meaning {
            text: None,
            ..meaning
        }
    }

    /// The same key again, as it is held. Accents aren't put on top of each other.
    pub fn repeat(&mut self, number: u16) -> Meaning {
        self.meaning(number, false)
    }

    fn meaning(&mut self, number: u16, composes: bool) -> Meaning {
        let number = u32::from(number) + OFFSET;
        // SAFETY: as above, and `text_of` has as much memory as it says
        unsafe {
            let symbol = (self.xkb.xkb_state_key_get_one_sym)(self.state, number);
            // What it would write without Ctrl, which makes characters for terminals of letters. winit does the same.
            let own = || {
                // This counts the 0 at the end, too.
                let write = |to, size| (self.xkb.xkb_keysym_to_utf8)(symbol, to, size) - 1;
                text_of(write)
            };
            let plain = |text: Option<String>| Meaning {
                key: super::keys::key(symbol, text.as_deref()),
                text,
            };
            let Some(composing) = self.composing.as_ref().filter(|_| composes) else {
                return plain(own());
            };
            (composing.xkb.xkb_compose_state_feed)(composing.state, symbol);
            match (composing.xkb.xkb_compose_state_get_status)(composing.state) {
                xkb_compose_status::XKB_COMPOSE_COMPOSED => {
                    let text = text_of(|to, size| {
                        (composing.xkb.xkb_compose_state_get_utf8)(composing.state, to, size)
                    });
                    (composing.xkb.xkb_compose_state_reset)(composing.state);
                    Meaning {
                        key: text.clone().unwrap_or_else(|| "Unidentified".to_owned()),
                        text,
                    }
                }
                xkb_compose_status::XKB_COMPOSE_COMPOSING => Meaning {
                    key: super::keys::key(symbol, None),
                    text: None,
                },
                xkb_compose_status::XKB_COMPOSE_CANCELLED => {
                    (composing.xkb.xkb_compose_state_reset)(composing.state);
                    Meaning {
                        key: super::keys::key(symbol, own().as_deref()),
                        text: None,
                    }
                }
                _ => plain(own()),
            }
        }
    }

    /// Whether it goes on while it is held
    pub fn repeats(&self, number: u16) -> bool {
        // SAFETY: The keymap is there as long as this.
        unsafe { (self.xkb.xkb_keymap_key_repeats)(self.keymap, u32::from(number) + OFFSET) == 1 }
    }

    fn has(&self, name: &CStr) -> bool {
        let active = xkb_state_component::XKB_STATE_MODS_EFFECTIVE;
        // SAFETY: The state is there, and the name is only read.
        unsafe { (self.xkb.xkb_state_mod_name_is_active)(self.state, name.as_ptr(), active) == 1 }
    }

    /// Whether Ctrl and Alt are down, as for switching to another console
    pub fn has_ctrl_alt(&self) -> bool {
        self.has(c"Control") && self.has(c"Mod1")
    }

    pub fn lights(&self) -> Lights {
        Lights {
            caps: self.has(c"Lock"),
            num: self.has(c"Mod2"),
        }
    }

    /// No key is down any more. What is locked stays so.
    pub fn let_go(&mut self) {
        // SAFETY: as above
        unsafe {
            let of = |part| (self.xkb.xkb_state_serialize_mods)(self.state, part);
            let locked = of(xkb_state_component::XKB_STATE_MODS_LOCKED);
            let layout = (self.xkb.xkb_state_serialize_layout)(
                self.state,
                xkb_state_component::XKB_STATE_LAYOUT_LOCKED,
            );
            let new = (self.xkb.xkb_state_new)(self.keymap);
            if new != null_mut() {
                (self.xkb.xkb_state_unref)(self.state);
                self.state = new;
            }
            (self.xkb.xkb_state_update_mask)(self.state, 0, 0, locked, 0, 0, layout);
            if let Some(composing) = &self.composing {
                (composing.xkb.xkb_compose_state_reset)(composing.state);
            }
        }
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        self.composing = None;
        // SAFETY: Nobody else has them.
        unsafe {
            (self.xkb.xkb_state_unref)(self.state);
            (self.xkb.xkb_keymap_unref)(self.keymap);
            (self.xkb.xkb_context_unref)(self.context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_says_what_the_layout_is() {
        let find = |vars: &[(&str, &str)], files: &[(&str, &str)]| {
            let of = |all: &[(&str, &str)], name: &str| {
                let found = all.iter().find(|(n, _)| *n == name);
                found.map_or_else(String::new, |(_, v)| (*v).to_owned())
            };
            Names::find(|name| of(vars, name), |path| of(files, path))
        };
        let debian = "# a comment\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"de,us\"\nXKBVARIANT=\"\"\nBACKSPACE=\"guess\"\n";
        let found = find(&[], &[("/etc/default/keyboard", debian)]);
        assert_eq!((&*found.layout, &*found.model), ("de,us", "pc105"));
        let variable = [("XKB_DEFAULT_LAYOUT", "fr")];
        let found = find(&variable, &[("/etc/default/keyboard", debian)]);
        assert_eq!((&*found.layout, &*found.model), ("fr", ""));
        let x11 = "Section \"InputClass\"\n  Option \"XkbLayout\" \"es\"\n  Option \"XkbVariant\" \"nodeadkeys\"\nEndSection";
        let files = [
            ("/etc/vconsole.conf", "KEYMAP=es"),
            ("/etc/X11/xorg.conf.d/00-keyboard.conf", x11),
        ];
        let found = find(&[], &files);
        assert_eq!((&*found.layout, &*found.variant), ("es", "nodeadkeys"));
        assert_eq!(find(&[], &[]), Names::default());
    }

    /// Where the system has libxkbcommon and its data
    fn layout(name: &str) -> Option<Layout> {
        let names = Names {
            layout: name.to_owned(),
            ..Names::default()
        };
        Layout::new(&names).ok()
    }

    #[test]
    fn german_letters() {
        let Some(mut layout) = layout("de") else {
            return;
        };
        let text = |meaning: Meaning| meaning.text.unwrap_or_default();
        assert_eq!(text(layout.press(21)), "z");
        layout.release(21);
        assert_eq!(layout.press(42).key, "Shift");
        assert_eq!(text(layout.press(39)), "Ö");
        assert_eq!(text(layout.repeat(39)), "Ö");
        assert_eq!(layout.release(39).text, None);
        layout.release(42);
        // An accent, and the letter for it
        let accent = layout.press(13);
        assert_eq!((&*accent.key, accent.text), ("Dead", None));
        assert_eq!(text(layout.press(18)), "é");
        layout.release(18);
        assert_eq!(text(layout.press(18)), "e");
        layout.release(18);
        assert!(layout.repeats(18) && !layout.repeats(42));
    }

    #[test]
    fn nothing_stays_down() {
        let Some(mut layout) = layout("us") else {
            return;
        };
        layout.press(58);
        layout.release(58);
        assert!(layout.lights().caps);
        layout.press(29);
        layout.press(56);
        assert!(layout.has_ctrl_alt());
        assert_eq!(
            layout.press(30).key,
            "A",
            "the letter, not what Ctrl makes of it"
        );
        layout.let_go();
        assert!(!layout.has_ctrl_alt());
        assert_eq!(
            layout.press(30).text.as_deref(),
            Some("A"),
            "Caps Lock stays"
        );
    }
}
