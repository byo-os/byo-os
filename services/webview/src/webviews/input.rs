//! Keys and pointers.

use std::time::Instant;

use byo::Prop;
use byo_kit::keys::{KeyStyle, is_shortcut};
use byo_kit::mac_keys;
use byo_kit::out::flag;
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use super::{SEARCH, WISH, WebViews, handled, of_hub, split};
use crate::asks::Ask;
use crate::exchange::{self};
use crate::{address, keys, over, platform, record};

impl WebViews {
    /// A key while a page has the focus. What the page doesn't get goes on to what the app has around it.
    pub(super) fn key(&mut self, n: u64, is_down: bool, props: &[Prop]) -> bool {
        let Some(view) = self.views.get(&n) else {
            return false;
        };
        let mut own = view.settings.keys.iter();
        let is_for_app = own.any(|keys| is_shortcut(keys, props));
        if is_down && (is_for_app || view.view.is_none() || !view.asks.is_empty()) {
            return false;
        }
        let is_full = view.settings.is_full;
        if is_full && is_down && get(props, "key") == Some("Escape") {
            self.view(n, "view_exit_fullscreen", record! {});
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
            false => {
                let pressed = self.replaced.remove(&code);
                pressed.unwrap_or_else(|| props.to_vec())
            }
        };
        let id = self.id();
        if is_down {
            self.pressed.insert(id, (n, props.to_vec()));
        }
        self.view(
            n,
            "view_enqueue_key_event",
            record! { input_id: id, event: keys::key(is_down, &sent) },
        );
        true
    }

    /// Returns the answer to an event of a page.
    pub(super) fn page_event(&mut self, n: u64, kind: &str, props: &[Prop]) -> Vec<Prop> {
        let Some(view) = self.views.get_mut(&n) else {
            return handled(false);
        };
        match kind {
            "pointerdown" => {
                view.is_for_window = view.is_for_window_at(props);
                if view.is_for_window {
                    // What nobody takes at the top of a window moves it.
                    return handled(false);
                }
            }
            "pointerup" | "pointercancel" if std::mem::take(&mut view.is_for_window) => {
                return handled(false);
            }
            "click" | "dblclick" => return handled(!view.is_for_window_at(props)),
            _ => {}
        }
        let (mut wants, answer) = view.over.follow(&mut view.fingers, kind, props);
        if matches!(kind, "keydown" | "textinput" | "composition" | "blur") {
            wants.extend(view.over.end());
        }
        if !wants.is_empty() || answer.is_some() {
            self.carry(n, wants);
        }
        if let Some((answer, shows_menu)) = answer {
            if shows_menu {
                self.show_context(n);
            }
            return answer;
        }
        match kind {
            "pointercancel" => self.mouse_event(n, "pointerup", &keys::cancelled(props), None),
            _ => self.mouse_event(n, kind, props, None),
        }
    }

    /// What someone does in a page, besides what fingers mean. `clicks` is how many presses in a row this is, if that is
    /// known.
    pub(super) fn mouse_event(
        &mut self,
        n: u64,
        kind: &str,
        props: &[Prop],
        clicks: Option<i32>,
    ) -> Vec<Prop> {
        let Some(view) = self.views.get_mut(&n) else {
            return handled(false);
        };
        let ratio = view.ratio;
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let mouse = match kind {
            "pointerdown" => "MouseDown",
            "pointerup" => "MouseUp",
            "pointermove" => "MouseMove",
            "pointerleave" => "MouseLeave",
            "keydown" | "keyup" => return handled(self.key(n, kind == "keydown", props)),
            "scroll" => {
                let is_elastic = !self.look.theme.has_hard_ends();
                if !view.fingers.is_news(props, is_elastic) {
                    return handled(true);
                }
                let id = self.id();
                self.view(
                    n,
                    "view_enqueue_mouse_event",
                    record! { input_id: id, event: keys::wheel(props, ratio, is_elastic) },
                );
                return handled(true);
            }
            "pinch" => {
                let event = keys::pinch(props, ratio);
                let is_known = event.is_some();
                if let Some(event) = event {
                    self.view(n, "view_enqueue_pinch_event", record! { event: event });
                }
                return handled(is_known);
            }
            "focus" | "blur" => {
                let has_focus = kind == "focus";
                let had_focus = view.seat.is_some();
                view.seat = has_focus.then_some(seat);
                view.is_over = has(props, "over");
                let page = view.view;
                if has_focus {
                    self.tell_actions(n);
                } else {
                    view.said_actions.clear();
                    self.replaced.clear();
                    if had_focus {
                        self.page(|page| page.remove("app-actions", &format!("edit-{n}")));
                    }
                }
                self.view(
                    n,
                    "view_set_has_system_focus",
                    record! { has_system_focus: has_focus },
                );
                if let Some(hub) = self.hub_of(n).filter(|_| has_focus) {
                    hub.tell("active_view_changed", record! { view_id: page });
                }
                return handled(true);
            }
            "textinput" => {
                let count = |name| number(props, name).unwrap_or(0.0) as i32;
                let (before, after) = (count("delete-before"), count("delete-after"));
                let text = get(props, "text").unwrap_or_default();
                self.view(
                    n,
                    "view_commit_text_from_input_method",
                    record! { text: text, replacement_start: -before, replacement_length: before + after },
                );
                return handled(true);
            }
            "composition" => {
                let caret = view.ime.get("caret_rect").clone();
                view.set_spot(&caret);
                self.view(
                    n,
                    "view_set_marked_text_from_input_method",
                    record! { text: get(props, "text").unwrap_or_default() },
                );
                return handled(true);
            }
            _ => return handled(false),
        };
        let clicks = clicks.unwrap_or_else(|| match kind {
            "pointerdown" => view.count(props, Instant::now()),
            "pointerup" => view.last_count(),
            _ => 0,
        });
        if matches!(kind, "pointerdown" | "pointerup") {
            view.pointer = number(props, "x").zip(number(props, "y"));
        }
        if kind == "pointerdown" {
            let is_document = view.settings.is_untrusted;
            if number(props, "button") == Some(2.0)
                && let Some(here) = self.here(n, &seat)
            {
                self.words.pressed(&here);
            }
            self.page(|page| page.focus(&format!("page-{n}"), &seat));
            let delta = match number(props, "button").map(|b| b as i32) {
                Some(3) => -1,
                Some(4) => 1,
                _ => 0,
            };
            if delta != 0 {
                if !is_document {
                    self.view(
                        n,
                        "view_traverse_the_history_by_delta",
                        record! { delta: delta },
                    );
                }
                return handled(true);
            }
        }
        let id = self.id();
        self.view(
            n,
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

    /// Something about a notification, a download or a player of an engine
    pub(super) fn hub_event(&mut self, hub: u64, id: &str, kind: &str, props: &[Prop]) -> bool {
        if id == "player" {
            if kind == "activate" {
                let place = self.hub(hub).map(|h| h.place.clone());
                let mut views = self.views.values();
                let loud = views.find(|v| Some(&v.place) == place.as_ref() && v.is_audible);
                let loud = loud.map(|v| v.n);
                return loud.is_some_and(|n| self.offer(n, "raise", &[]));
            }
            let Some(action) = exchange::media_action(kind) else {
                return false;
            };
            let to = number(props, "position").map(|p| p / 1000.0);
            self.tell(
                hub,
                "media_session_action",
                record! { action: action, seek_time: to },
            );
            return true;
        }
        let Some((name, number)) = split(id) else {
            return false;
        };
        if name == "note" {
            let by_user = get(props, "reason") == Some("dismissed");
            match kind {
                "activate" => self.tell(hub, "notification_clicked", record! { id: number }),
                "close" => self.tell(
                    hub,
                    "notification_closed",
                    record! { id: number, by_user: by_user },
                ),
                _ => return false,
            }
            if let Some(hub) = self.hub_mut(hub) {
                hub.notes.remove(&number);
            }
            self.page(|page| page.remove("notification", &format!("h{hub}-{id}")));
            return true;
        }
        let mut page = Page::new(());
        let Some(at) = self.hubs.iter().position(|h| h.number == hub) else {
            return false;
        };
        let wishes = self.hubs[at].downloads.event(name, number, kind, &mut page);
        page.send(&self.out);
        wishes.into_iter().for_each(|wish| self.grant(hub, wish));
        true
    }

    pub(super) fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let seat = seat.as_str();
        if let Some((hub, id)) = of_hub(id) {
            return handled(self.hub_event(hub, id, kind, props));
        }
        if self.installer.event(kind, id, &self.out) {
            self.installer_changed();
            return handled(true);
        }
        if let Some((n, part)) = over::part(id) {
            let Some(view) = self.views.get_mut(&n) else {
                return handled(false);
            };
            let (wants, answer) = view.over.event(part, kind, props);
            self.carry(n, wants);
            return answer;
        }
        if id == WISH {
            self.look.wish(props);
            return handled(true);
        }
        if id == SEARCH {
            let search = get(props, "value").unwrap_or(address::ENGINES[0].0);
            search.clone_into(&mut self.search);
            return handled(true);
        }
        if self.words.setting(id, props) {
            return handled(true);
        }
        let Some((name, n)) = split(id) else {
            return handled(false);
        };
        if let Some(all) = self.words.event(name, n, kind, props) {
            self.carry_out(n, all, seat);
            return handled(true);
        }
        let is_known = match (name, kind) {
            ("page", _) => return self.page_event(n, kind, props),
            ("edit", "activate-action") => {
                self.edit(n, get(props, "name").unwrap_or_default(), seat)
            }
            ("root", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let space = (side("width"), side("height"));
                if space.0 >= 1.0
                    && space.1 >= 1.0
                    && let Some(view) = self.views.get_mut(&n)
                {
                    (view.space, view.ratio) = (space, side("scale").max(0.1));
                    view.over.fit(space, view.times());
                    self.fit(n);
                }
                true
            }
            ("card", "keydown") => {
                let ask = self.views.get(&n).and_then(|v| v.asks.front());
                let buttons = ask.map(Ask::buttons).unwrap_or_default();
                let chosen = match get(props, "key") {
                    Some("Enter") => buttons.last(),
                    Some("Escape") => buttons.first(),
                    _ => None,
                };
                if let Some((name, ..)) = chosen {
                    self.decide(n, name, seat);
                }
                chosen.is_some()
            }
            ("veil", _) => true,
            ("files", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                if let Some(view) = self.views.get_mut(&n) {
                    view.has_dialog = false;
                }
                let files = exchange::chosen_files(get(props, "paths").unwrap_or_default());
                self.view(
                    n,
                    "view_file_picker_closed",
                    record! { selected_files: files },
                );
                true
            }
            ("save", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                let path = path.map(|p| p.as_bytes().to_vec());
                if let Some((hub, request)) = self.saving.remove(&n) {
                    self.tell(
                        hub,
                        "answer_download_path",
                        record! { request_id: request, path: path },
                    );
                }
                true
            }
            ("pick", "close") => {
                self.picked(n, None);
                true
            }
            ("context", "close") => {
                self.page(|page| page.remove("popup", id));
                self.release_navigations(n);
                true
            }
            (
                "do-get-component" | "do-stop-component" | "do-component-info"
                | "do-show-components",
                "press",
            ) => {
                self.installer.act(&name["do-".len()..], &self.out);
                self.installer_changed();
                true
            }
            ("do-again", "press") => {
                // The address may be wrong, instead of the engine.
                let has_engine = self.hub_of(n).is_some_and(|h| h.trouble.is_none());
                match has_engine {
                    true => {
                        if let Some(view) = self.views.get_mut(&n) {
                            view.trouble = None;
                        }
                        self.load(n);
                    }
                    false => self.again(),
                }
                true
            }
            _ => self.press(name, n, kind, props, seat),
        };
        handled(is_known)
    }
}
