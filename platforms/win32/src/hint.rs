//! What a widget says about itself while the pointer rests on it, in a hint of Windows

use std::time::{Duration, Instant};

use byo_compositor::engine::NodeId;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR};

use crate::theme::wide;

/// How long the pointer has to rest
const REST: Duration = Duration::from_millis(500);

/// It is below the pointer, by so many pixels.
const BELOW: i32 = 20;

#[derive(Default)]
pub struct Hint {
    pub window: Option<HWND>,
    over: Option<(NodeId, String)>,
    since: Option<Instant>,
    is_shown: bool,
}

/// What has to be done with its window, while nothing is borrowed
pub struct News {
    window: Option<HWND>,
    text: Option<String>,
}

impl Hint {
    /// The pointer is on this one now. Each move begins its rest again.
    pub fn over(&mut self, over: Option<(NodeId, &str)>) {
        let is_same = match (&self.over, over) {
            (Some((id, text)), Some((new, other))) => *id == new && text == other,
            (None, None) => true,
            _ => false,
        };
        if is_same && self.is_shown {
            return;
        }
        self.over = over.map(|(id, text)| (id, text.to_owned()));
        // It also has to go if there is nothing to show.
        let has_work = self.over.is_some() || self.is_shown;
        self.since = has_work.then(Instant::now);
    }

    pub fn removed(&mut self, id: NodeId) {
        if self.over.as_ref().is_some_and(|(of, _)| *of == id) {
            self.over(None);
        }
    }

    pub fn next(&self) -> Option<Instant> {
        match self.over {
            Some(_) if !self.is_shown => self.since.map(|since| since + REST),
            _ => self.since,
        }
    }

    pub fn take(&mut self) -> Option<News> {
        if self.next()? > Instant::now() {
            return None;
        }
        self.since = None;
        self.is_shown = self.over.is_some();
        Some(News {
            window: self.window,
            text: self.over.as_ref().map(|(_, text)| text.clone()),
        })
    }
}

fn make() -> Option<HWND> {
    let wanted = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES,
    };
    let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
    // SAFETY: only calls with values that live long enough
    unsafe {
        let _ = InitCommonControlsEx(&wanted);
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            style,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .inspect_err(|e| eprintln!("Windows can’t show hints: {e}"))
        .ok()
    }
}

impl News {
    /// Returns the window of the hint, if it was made.
    pub fn show(self) -> Option<HWND> {
        let mut text = wide(self.text.as_deref().unwrap_or_default());
        let tool = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            lpszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        let from: *const TTTOOLINFOW = &tool;
        let tool = Some(LPARAM(from as isize));
        let is_new = self.window.is_none() && self.text.is_some();
        let window = if is_new { make()? } else { self.window? };
        // SAFETY: the structure and its text live until the end.
        unsafe {
            if is_new {
                SendMessageW(window, TTM_ADDTOOLW, None, tool);
                // Lines break at this width.
                SendMessageW(window, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(400)));
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let place = ((at.y + BELOW) & 0xffff) << 16 | at.x & 0xffff;
            SendMessageW(window, TTM_UPDATETIPTEXTW, None, tool);
            SendMessageW(
                window,
                TTM_TRACKPOSITION,
                None,
                Some(LPARAM(place as isize)),
            );
            let is_shown = WPARAM(usize::from(self.text.is_some()));
            SendMessageW(window, TTM_TRACKACTIVATE, Some(is_shown), tool);
        }
        Some(window)
    }
}
