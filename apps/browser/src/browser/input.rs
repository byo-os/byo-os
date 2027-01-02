//! Keys and pointers, for pages and for what is around them.

use std::time::Instant;

use byo::Prop;
use byo_kit::keys::{KeyStyle, is_shortcut};
use byo_kit::mac_keys;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use super::Browser;
use crate::over::Want;
use crate::{draw, keys, platform, record};

impl Browser {
    pub(super) fn shortcut(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let digit = get(props, "key")
            .and_then(|k| k.parse::<usize>().ok())
            .filter(|d| (1..=9).contains(d));
        let has_command = has(props, "mod-meta") || has(props, "mod-ctrl");
        if let Some(digit) =
            digit.filter(|_| has_command && !has(props, "mod-shift") && !has(props, "mod-alt"))
        {
            let tabs = self.at(n).map(|w| w.tabs.clone()).unwrap_or_default();
            // The last one is 9, however many there are.
            let t = if digit == 9 {
                tabs.last()
            } else {
                tabs.get(digit - 1)
            };
            if let Some(&t) = t {
                self.choose(n, t);
                self.focus_page(t, seat);
            }
            return true;
        }
        let more = [
            ("full", "F11"),
            ("reload", "F5"),
            ("reload-all", "Ctrl+F5"),
            ("back", "BrowserBack"),
            ("forward", "BrowserForward"),
        ];
        let items = draw::MENUS
            .iter()
            .flat_map(|(_, items)| items.iter())
            .map(|(name, _, keys)| (*name, *keys));
        let found = items
            .chain(more)
            .find(|(_, keys)| !keys.is_empty() && is_shortcut(keys, props));
        // On a Mac, ⌘[ is back.
        let mac = match get(props, "code") {
            Some("BracketLeft") if has(props, "mod-meta") => Some(if has(props, "mod-shift") {
                "previous-tab"
            } else {
                "back"
            }),
            Some("BracketRight") if has(props, "mod-meta") => Some(if has(props, "mod-shift") {
                "next-tab"
            } else {
                "forward"
            }),
            // What is on that key together with Shift depends on the keyboard.
            Some("Backslash")
                if has_command && has(props, "mod-shift") && !has(props, "mod-alt") =>
            {
                Some("all-tabs")
            }
            _ => None,
        };
        match mac.or(found.map(|(name, _)| name)) {
            Some(name) => self.act(n, name, seat),
            None if get(props, "key") == Some("Escape") => self.escape(n, seat),
            None => false,
        }
    }

    pub(super) fn escape(&mut self, n: u64, seat: &str) -> bool {
        let Some(window) = self.at(n) else {
            return false;
        };
        if window.is_addressing {
            self.leave_address(n);
            if let Some(t) = self.front(n) {
                self.focus_page(t, seat);
            }
        } else if window.finding.is_some() {
            return self.act(n, "find-end", seat);
        } else if let Some(t) = self.front(n).filter(|t| self.tabs[t].is_loading) {
            self.view(t, "view_stop_loading", record! {});
        } else {
            return false;
        }
        true
    }

    /// A key while a page has the focus
    pub(super) fn key(&mut self, t: u64, kind: &str, props: &[Prop]) -> bool {
        let Some(tab) = self.tabs.get(&t) else {
            return false;
        };
        let n = tab.window;
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let is_down = kind == "keydown";
        // Pages can't keep someone from leaving them.
        let first = [
            "Ctrl+T",
            "Ctrl+N",
            "Ctrl+Shift+N",
            "Ctrl+W",
            "Ctrl+Shift+W",
            "Ctrl+Shift+T",
            "Ctrl+Tab",
            "Ctrl+Shift+Tab",
        ];
        let is_digit = get(props, "key")
            .is_some_and(|k| k.len() == 1 && k.chars().all(|c| c.is_ascii_digit() && c != '0'));
        let is_ours = first.iter().any(|keys| is_shortcut(keys, props))
            || is_digit && (has(props, "mod-meta") || has(props, "mod-ctrl"));
        if is_down && (is_ours || tab.view.is_none() || !tab.asks.is_empty()) {
            return self.shortcut(n, props, &seat);
        }
        if self.at(n).is_some_and(|w| w.is_full) && is_down && get(props, "key") == Some("Escape") {
            self.view(t, "view_exit_fullscreen", record! {});
        }
        let code = get(props, "code").unwrap_or_default().to_owned();
        let other = match (self.keys == KeyStyle::Mac, platform::HAS_MAC_KEYS) {
            _ if !is_down => None,
            (true, false) => mac_keys::translate(props, false).map(|o| o.props()),
            (false, true) => keys::for_a_mac(props),
            _ => None,
        };
        let sent = match is_down {
            true => {
                let sent = other.unwrap_or_else(|| props.to_vec());
                self.replaced.insert(code, sent.clone());
                sent
            }
            // It is the same one that was pressed.
            false => self
                .replaced
                .remove(&code)
                .unwrap_or_else(|| props.to_vec()),
        };
        let id = self.id();
        if is_down {
            self.pressed.insert(id, (t, props.to_vec()));
        }
        self.view(
            t,
            "view_enqueue_key_event",
            record! { input_id: id, event: keys::key(is_down, &sent) },
        );
        true
    }

    /// The place for the page of a tab has another size. It has none while nobody sees it.
    pub(super) fn resized(&mut self, t: u64, props: &[Prop]) {
        let side = |name| number(props, name).unwrap_or(0.0);
        let (space, ratio) = ((side("width"), side("height")), side("scale").max(0.1));
        let Some(tab) = self
            .tabs
            .get_mut(&t)
            .filter(|_| space.0 >= 1.0 && space.1 >= 1.0)
        else {
            return;
        };
        let n = tab.window;
        tab.space = Some((space, ratio));
        if self.front(n) != Some(t) {
            return self.fit(t);
        }
        let Some(window) = self.window(n) else {
            return;
        };
        (window.space, window.ratio) = (space, ratio);
        // The others have the same size once they are shown.
        for other in window.tabs.clone() {
            if other != t
                && let Some(tab) = self.tabs.get_mut(&other)
            {
                tab.space = None;
            }
            self.fit(other);
        }
        self.draw(n);
    }

    /// Returns the answer to an event of a page.
    pub(super) fn page_event(&mut self, t: u64, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let window = self.tabs.get(&t).and_then(|tab| self.at(tab.window));
        let is_phone = window.is_some_and(|w| w.is_phone);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return vec![val("handled", "false")];
        };
        tab.fingers.is_phone = is_phone;
        let (mut wants, answer) = tab.over.follow(&mut tab.fingers, kind, props);
        if matches!(kind, "keydown" | "textinput" | "composition" | "blur") {
            wants.extend(tab.over.end());
        }
        if !wants.is_empty() || answer.is_some() {
            self.carry(t, wants);
        }
        let Some((answer, shows_menu)) = answer else {
            return match kind {
                "pointercancel" => self.mouse_event(t, "pointerup", &keys::cancelled(props), None),
                _ => self.mouse_event(t, kind, props, None),
            };
        };
        if shows_menu {
            self.show_context(t);
        }
        answer
    }

    /// What someone has done with what is on top of a page, and how that looks now
    pub(super) fn carry(&mut self, t: u64, wants: Vec<Want>) {
        for want in wants {
            match want {
                Want::Tell(port, message) => {
                    if let Some(engine) = &self.engine {
                        engine.tell_page(port, &message);
                    }
                }
                Want::Steps(steps) => {
                    for step in steps {
                        self.mouse_event(t, step.kind, &step.props, step.count);
                    }
                }
                Want::Edit(name) => {
                    self.act_on(t, name, "");
                }
                Want::Fit => self.fit(t),
                Want::Menu => self.show_context(t),
            }
        }
        if let Some(tab) = self.tabs.get_mut(&t) {
            let mut page = Page::new(());
            tab.draw_over(t, &mut page);
            page.send(&self.out);
        }
    }

    /// What someone does in a page, besides what fingers mean. `clicks` is how many presses in a row this is, if that is
    /// known.
    pub(super) fn mouse_event(
        &mut self,
        t: u64,
        kind: &str,
        props: &[Prop],
        clicks: Option<i32>,
    ) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let ratio = self.ratio(t);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return handled(false);
        };
        let n = tab.window;
        if matches!(kind, "pointerdown" | "keydown") {
            tab.touched = Some(Instant::now());
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mouse = match kind {
            "pointerdown" => "MouseDown",
            "pointerup" => "MouseUp",
            "pointermove" => "MouseMove",
            "pointerleave" => "MouseLeave",
            "keydown" | "keyup" => return handled(self.key(t, kind, props)),
            "scroll" => {
                if !self.scroll(t, props) {
                    return handled(true);
                }
                let by = number(props, "delta-y").unwrap_or(0.0);
                if self.window(n).is_some_and(|w| w.has_scrolled(by)) {
                    self.draw(n);
                }
                return handled(true);
            }
            "pinch" => {
                let event = keys::pinch(props, ratio);
                let is_known = event.is_some();
                if let Some(event) = event {
                    self.view(t, "view_enqueue_pinch_event", record! { event: event });
                }
                return handled(is_known);
            }
            "focus" => {
                if let Some(window) = self.window(n)
                    && std::mem::replace(&mut window.is_addressing, false)
                {
                    self.leave_address(n);
                }
                self.view(
                    t,
                    "view_set_has_system_focus",
                    record! { has_system_focus: true },
                );
                self.tell(
                    "active_view_changed",
                    record! { view_id: self.tabs[&t].view },
                );
                return handled(true);
            }
            "blur" => {
                self.replaced.clear();
                self.view(
                    t,
                    "view_set_has_system_focus",
                    record! { has_system_focus: false },
                );
                return handled(true);
            }
            "textinput" => {
                let count = |name| number(props, name).unwrap_or(0.0) as i32;
                self.type_text(
                    t,
                    get(props, "text").unwrap_or_default(),
                    count("delete-before"),
                    count("delete-after"),
                );
                return handled(true);
            }
            "composition" => {
                self.put_spot_at_caret(t);
                self.view(
                    t,
                    "view_set_marked_text_from_input_method",
                    record! { text: get(props, "text").unwrap_or_default() },
                );
                return handled(true);
            }
            _ => return handled(false),
        };
        let clicks = clicks.unwrap_or_else(|| match kind {
            "pointerdown" => tab.count(props, Instant::now()),
            "pointerup" => tab.press.map_or(1, |(.., count)| count),
            _ => 0,
        });
        if matches!(kind, "pointerdown" | "pointerup") {
            tab.pointer = number(props, "x").zip(number(props, "y"));
        }
        if kind == "pointerdown" {
            if number(props, "button") == Some(2.0)
                && let Some(here) = self.here(t, &seat)
            {
                self.words.pressed(&here);
            }
            let is_addressing = self.at(n).is_some_and(|w| w.is_addressing);
            if is_addressing {
                self.leave_address(n);
            }
            self.page(|page| page.focus(&format!("page-{t}"), &seat));
            match number(props, "button").map(|b| b as i32) {
                Some(3) => return handled(self.act(n, "back", &seat)),
                Some(4) => return handled(self.act(n, "forward", &seat)),
                _ => {}
            }
        }
        let id = self.id();
        self.view(
            t,
            "view_enqueue_mouse_event",
            record! { input_id: id, event: keys::pointer(mouse, props, ratio, clicks) },
        );
        let mut answer = handled(true);
        if kind == "pointerdown" {
            // So that a selection can go on outside.
            answer.push(flag("capture"));
        }
        answer
    }

    pub(super) fn body_key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let Some(window) = self.window(n) else {
            return false;
        };
        let count = window.guesses.len();
        if window.is_addressing && count > 0 {
            match get(props, "key") {
                Some("ArrowDown") => window.guess = (window.guess + 1) % count,
                Some("ArrowUp") => window.guess = (window.guess + count - 1) % count,
                _ => return self.shortcut(n, props, seat),
            }
            self.draw(n);
            return true;
        }
        self.shortcut(n, props, seat)
    }
}
