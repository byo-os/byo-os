//! The keyboard on the screen, for passwords. For all other text, Windows shows it by itself, as a field of XAML has the focus then. That
//! of a password gets its letters from keys only, see `writer.rs`, so we ask for it after someone has touched the field.

use std::cell::Cell;

use byo_compositor::engine::NodeId;
use byo_host_win32::access::what::{self, Seen};
use windows::UI::ViewManagement::InputPane;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::IInputPaneInterop;
use windows_core::{Result, factory};

use crate::host::Host;
use crate::xaml::OrSay;

#[derive(Default)]
pub struct Pane {
    /// A finger was there last, not a mouse or a key.
    has_touched: Cell<bool>,
    /// Where a finger has just pressed
    pressed: Cell<Option<(NodeId, (f32, f32))>>,
    /// The field that we have shown the keyboard for, and its window
    shown: Cell<Option<(NodeId, NodeId)>>,
}

impl Pane {
    pub fn touched(&self, window: NodeId, at: (f32, f32)) {
        self.has_touched.set(true);
        self.pressed.set(Some((window, at)));
    }

    /// Someone uses a mouse or a keyboard. That on the screen types like one, so it stays if it is there.
    pub fn untouched(&self) {
        self.has_touched.set(false);
    }
}

fn pane(window: HWND) -> Result<InputPane> {
    // SAFETY: only a call
    unsafe { factory::<InputPane, IInputPaneInterop>()?.GetForWindow(window) }
}

impl Host {
    /// Show the keyboard, or put it away. The focus is where it belongs now.
    pub fn place_pane(&self) {
        let pressed = self.pane.pressed.take();
        let shown = self.pane.shown.get();
        let (wanted, is_again, takes_text) = {
            let Ok(known) = self.known() else {
                return;
            };
            let active = self.active.get();
            let field = known.typing().node.filter(|id| {
                what::is_password(&known, *id) && known.scene().window_of(*id) == active
            });
            let is_in = |(window, (x, y)): (NodeId, (f32, f32))| {
                let front = known.scene().at(window, x, y);
                front
                    .zip(field)
                    .is_some_and(|(front, field)| known.scene().is_in(front, field))
            };
            // Someone may have put it away.
            (
                field.zip(active),
                pressed.is_some_and(is_in),
                known.typing().is_on,
            )
        };
        if let Some((field, window)) = wanted {
            let is_new = shown != wanted && self.pane.has_touched.get();
            if !is_new && !is_again {
                return;
            }
            self.pane.shown.set(Some((field, window)));
            if let Some(handle) = self.handle(window) {
                let asked = pane(handle).and_then(|pane| pane.TryShow());
                asked.or_say("show the keyboard on the screen");
            }
        } else if let Some((_, window)) = self.pane.shown.take()
            // Other text needs it, too.
            && !takes_text
            && let Some(handle) = self.handle(window)
        {
            let asked = pane(handle).and_then(|pane| pane.TryHide());
            asked.or_say("put the keyboard on the screen away");
        }
    }
}
