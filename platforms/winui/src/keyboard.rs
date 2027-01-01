//! Keys. The engine gets all of them first, whatever has the focus in XAML, and Windows those that nobody had a use for.

use byo_compositor::engine::{Input, KeyLeft, NodeId};
use byo_host_win32::input::{ONLY_ASK, letter};
use byo_host_win32::keys as names;
use byo_winui_bindings::*;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_CLOSE, SC_KEYMENU, WM_SYSCOMMAND};
use windows_core::{EventRevoker, IInspectable, Interface, Ref, Result};

use crate::host::{Host, host};
use crate::typing::{Key, Said, Writes};
use crate::xaml::{OrSay, Xaml};

/// Hear about all keys in a window.
pub fn listen(root: &Canvas, window: NodeId) -> Result<Vec<EventRevoker>> {
    let ui = root.ui()?;
    let letters = ui.CharacterReceived(move |_, args| {
        if let (Some(host), Some(args)) = (host(), args.as_ref()) {
            host.letter(window, args).or_say("take a letter");
        }
    })?;
    Ok(keys(&ui, window)?.into_iter().chain([letters]).collect())
}

/// Hear about the keys in something before it does.
pub fn keys(ui: &IUIElement, window: NodeId) -> Result<[EventRevoker; 2]> {
    let hear = move |down: bool| {
        move |_: Ref<IInspectable>, args: Ref<KeyRoutedEventArgs>| {
            if let (Some(host), Some(args)) = (host(), args.as_ref()) {
                host.key(window, args, down).or_say("take a key");
            }
        }
    };
    Ok([
        ui.PreviewKeyDown(hear(true))?,
        ui.PreviewKeyUp(hear(false))?,
    ])
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: only a call. The first bit says that it is down.
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

/// What a key writes now, with all others that are down
fn writes(vk: u16, place: u32) -> Writes {
    let (has_ctrl, has_alt) = (is_down(VK_CONTROL), is_down(VK_MENU));
    // Both together are AltGr.
    if names::named(vk).is_some() || has_ctrl != has_alt {
        return Writes::Nothing;
    }
    let mut held = [0u8; 256];
    let mut units = [0u16; 8];
    // SAFETY: both lists are as long as they have to be.
    let count = unsafe {
        let _ = GetKeyboardState(&mut held);
        let layout = GetKeyboardLayout(0);
        let key = u32::from(vk);
        ToUnicodeEx(key, place, &held, &mut units, ONLY_ASK, Some(layout))
    };
    if count < 0 {
        return Writes::Dead;
    }
    let count = usize::try_from(count).unwrap_or(0).min(units.len());
    let text = String::from_utf16_lossy(&units[..count]);
    match names::written(&text) {
        None => Writes::Nothing,
        // A control that has the focus must not see this one. After an accent, it writes something else.
        Some(" ") => Writes::Now(" ".to_owned()),
        Some(text) => Writes::Soon(text.to_owned()),
    }
}

impl Host {
    fn key(&self, window: NodeId, args: &KeyRoutedEventArgs, down: bool) -> Result<()> {
        self.read_writer(window);
        // A menu or an input method has all keys as long as it has something open.
        let is_for_others = self.has_menu() || self.writing.is_composing();
        if is_for_others && down {
            // The engine only hears that the one is released that has opened it.
            return Ok(());
        }
        let args: IKeyRoutedEventArgs = args.cast()?;
        let vk = args.Key()?.0 as u16;
        // These are for input methods, and for text without a key.
        if vk == VK_PROCESSKEY.0 || vk == VK_PACKET.0 {
            self.typist.borrow_mut().others_write();
            return Ok(());
        }
        let status = args.KeyStatus()?;
        let mut place = (status.scan_code & 0xff) as u16;
        if place == 0 {
            // Some programs that press keys don't say where they are.
            // SAFETY: only a call
            place = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
        } else if status.is_extended_key {
            place |= 0xe000;
        }
        let writes = match down {
            true => writes(vk, u32::from(place)),
            false => Writes::Nothing,
        };
        let name = match (names::named(vk), &writes) {
            (Some(name), _) => name.to_owned(),
            (None, Writes::Now(text) | Writes::Soon(text)) => text.clone(),
            (None, Writes::Nothing | Writes::Dead) => letter(VIRTUAL_KEY(vk), u32::from(place)),
        };
        if down && (matches!(name.as_str(), "Tab" | "Alt") || name.starts_with("Arrow")) {
            self.uses_keys.set(true);
        }
        let key = Key {
            vk,
            key: name,
            code: names::code(place),
            repeat: down && status.was_key_down,
        };
        // XAML only says what it writes if nobody has taken it.
        let waits = is_for_others || matches!(writes, Writes::Soon(_) | Writes::Dead);
        let said = match down {
            true => self.typist.borrow_mut().down(key, writes),
            false => self.typist.borrow_mut().up(key),
        };
        self.type_out(window, said);
        match waits {
            true => Ok(()),
            false => args.SetHandled(true),
        }
    }

    fn letter(&self, window: NodeId, args: &CharacterReceivedRoutedEventArgs) -> Result<()> {
        if self.has_menu() {
            return Ok(());
        }
        let args: ICharacterReceivedRoutedEventArgs = args.cast()?;
        let said = self.typist.borrow_mut().letter(args.Character()?);
        self.type_out(window, said);
        args.SetHandled(true)
    }

    pub fn type_out(&self, window: NodeId, said: Vec<Said>) {
        for said in said {
            match said {
                Said::Key {
                    key,
                    code,
                    text,
                    down,
                    repeat,
                } => self.input(Input::Key {
                    window,
                    key,
                    code: code.to_owned(),
                    text,
                    down,
                    repeat,
                }),
                Said::Text(text) if self.writing.takes_text() => self.input(Input::Text { text }),
                Said::Text(text) => {
                    for down in [true, false] {
                        self.input(Input::Key {
                            window,
                            key: text.clone(),
                            code: String::new(),
                            text: down.then(|| text.clone()),
                            down,
                            repeat: false,
                        });
                    }
                }
            }
        }
    }

    /// Open the menu of what has the focus, if it has one.
    fn open_focused(&self) {
        let focused = self.scene.borrow().focused();
        let windows = self.windows.borrow();
        let native = focused.and_then(|id| windows.values().find_map(|w| w.view.native(id)));
        if let Some(native) = native {
            native.open().or_say("open a menu");
        }
    }

    /// Nobody in the app had a use for this key.
    pub fn key_left(&self, key: &KeyLeft) {
        if key.repeat || key.ctrl || key.meta {
            return;
        }
        let opens = match key.key.as_str() {
            "ArrowDown" | "ArrowUp" => true,
            "Enter" | " " | "F4" => !key.alt,
            _ => false,
        };
        if opens {
            self.open_focused();
        }
        if !key.alt {
            return;
        }
        let (command, letter) = match key.key.as_str() {
            "F4" => (SC_CLOSE, 0),
            " " => (SC_KEYMENU, b' '),
            _ => return,
        };
        let Some(handle) = self.active.get().and_then(|id| self.handle(id)) else {
            return;
        };
        let (command, letter) = (WPARAM(command as usize), LPARAM(isize::from(letter)));
        // SAFETY: only a call
        let done = unsafe { PostMessageW(Some(handle), WM_SYSCOMMAND, command, letter) };
        if let Err(e) = done {
            eprintln!("can’t pass a key on to Windows: {e}");
        }
    }
}
