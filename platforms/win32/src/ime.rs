//! Input methods, for languages with more letters than keys. They only work while something takes text, and their
//! unfinished words are shown by the app, not in a window of Windows.

use std::ffi::c_void;

use byo_compositor::engine::{Input, NodeId, Typing};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::UI::Input::Ime::*;

use crate::host::Host;
use crate::keys::characters;

const NONE: HIMC = HIMC(std::ptr::null_mut());

/// They could keep passwords, or show them.
pub fn is_wanted(typing: &Typing) -> bool {
    typing.is_on && typing.purpose.as_deref() != Some("password")
}

/// Whether input methods work in a window
pub fn allow(window: HWND, is_allowed: bool) {
    // SAFETY: only calls
    unsafe {
        if is_allowed {
            let _ = ImmAssociateContextEx(window, NONE, IACE_DEFAULT);
        } else {
            ImmAssociateContext(window, NONE);
        }
    }
}

/// Do something with what the input method of a window has, if it has one.
fn with<T>(window: HWND, then: impl FnOnce(HIMC) -> T) -> Option<T> {
    // SAFETY: it is given back when nothing uses it any more.
    unsafe {
        let context = ImmGetContext(window);
        if context.is_invalid() {
            return None;
        }
        let result = then(context);
        let _ = ImmReleaseContext(window, context);
        Some(result)
    }
}

fn string(context: HIMC, which: IME_COMPOSITION_STRING) -> Vec<u16> {
    // SAFETY: the list has as many bytes as it was asked for.
    unsafe {
        let size = ImmGetCompositionStringW(context, which, None, 0);
        // Below 0, it is an error.
        let mut units = vec![0u16; usize::try_from(size).unwrap_or(0) / 2];
        if !units.is_empty() {
            let to: *mut c_void = units.as_mut_ptr().cast();
            let size = ImmGetCompositionStringW(context, which, Some(to), units.len() as u32 * 2);
            units.truncate(usize::try_from(size).unwrap_or(0) / 2);
        }
        units
    }
}

impl Host {
    /// Something else takes text now, or nothing.
    pub fn typing_changed(&self, was_wanted: bool) {
        let (is_wanted, all) = {
            let state = self.state.borrow();
            let all: Vec<(NodeId, HWND)> = state
                .windows
                .iter()
                .map(|(id, w)| (*id, w.handle))
                .collect();
            (is_wanted(&state.typing), all)
        };
        for (id, window) in all {
            // What is unfinished belongs to the last one.
            self.end_composing(window, CPS_CANCEL);
            if is_wanted != was_wanted {
                allow(window, is_wanted);
            }
            self.place_candidates(id, window);
        }
    }

    /// Finish what an input method has, before someone presses somewhere else.
    pub fn finish_composing(&self, window: HWND) {
        self.end_composing(window, CPS_COMPLETE);
    }

    fn end_composing(&self, window: HWND, how: NOTIFY_IME_INDEX) {
        if self.is_composing.get() {
            // SAFETY: only a call. It sends messages, but nothing is borrowed.
            with(window, |context| unsafe {
                let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, how, 0);
            });
        }
    }

    /// Lists of words are below the caret, or what takes text if there is none.
    pub fn place_candidates(&self, id: NodeId, window: HWND) {
        let rect = {
            let state = self.state.borrow();
            let node = state.typing.node.filter(|_| state.typing.is_on);
            let place = node.and_then(|node| state.scene.place(node));
            let scale = state.windows.get(&id).map_or(1.0, |w| w.scale);
            let place = place.filter(|place| place.window == id);
            place.map(|place| {
                let [x, y, w, h] = place.rect();
                let rect = match state.typing.caret {
                    Some([cx, cy, cw, ch]) => [x + cx, y + cy, cw, ch],
                    None => [x, y, w, h],
                };
                rect.map(|v| (v * scale).round() as i32)
            })
        };
        let Some([x, y, w, h]) = rect else {
            return;
        };
        let at = POINT { x, y: y + h };
        let area = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let list = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: at,
            rcArea: area,
        };
        // Some look at this one instead.
        let words = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: at,
            rcArea: area,
        };
        // SAFETY: both structures live as long as the calls.
        with(window, |context| unsafe {
            let _ = ImmSetCompositionWindow(context, &words);
            let _ = ImmSetCandidateWindow(context, &list);
        });
    }

    /// `WM_IME_COMPOSITION`: there is finished text, unfinished text, or both.
    pub fn composed(&self, id: NodeId, window: HWND, l: LPARAM) {
        let has = |which: IME_COMPOSITION_STRING| l.0 as u32 & which.0 != 0;
        let all = with(window, |context| {
            let finished = match has(GCS_RESULTSTR) {
                true => string(context, GCS_RESULTSTR),
                false => Vec::new(),
            };
            let unfinished = match has(GCS_COMPSTR) || has(GCS_CURSORPOS) {
                true => string(context, GCS_COMPSTR),
                false => Vec::new(),
            };
            // SAFETY: only a call
            let caret = unsafe { ImmGetCompositionStringW(context, GCS_CURSORPOS, None, 0) };
            // Without a place, it is at the end.
            let caret = usize::try_from(caret).map_or(usize::MAX, |caret| caret & 0xffff);
            (finished, unfinished, caret)
        });
        let Some((finished, unfinished, caret)) = all else {
            return;
        };
        if !finished.is_empty() {
            self.input(Input::Text {
                text: String::from_utf16_lossy(&finished),
            });
            // That has taken the place of the unfinished text.
            self.is_composing.set(false);
        }
        self.compose(&unfinished, caret);
        self.place_candidates(id, window);
    }

    /// `WM_IME_ENDCOMPOSITION`
    pub fn compose_nothing(&self) {
        self.compose(&[], 0);
    }

    fn compose(&self, units: &[u16], caret: usize) {
        let is_there = !units.is_empty();
        if self.is_composing.replace(is_there) || is_there {
            self.input(Input::Compose {
                text: String::from_utf16_lossy(units),
                caret: characters(units, caret),
            });
        }
    }
}
