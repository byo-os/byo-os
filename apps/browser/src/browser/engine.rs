//! What the engine says about pages, and what is shown of them.

use std::path::PathBuf;
use std::time::Instant;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::tr;
use byo_webview::contents;

use super::{APP, Asked, Browser};
use crate::asks::Ask;
use crate::exchange::{self};
use crate::swipe::{self};
use crate::wire::Value;
use crate::{address, draw, frames, keys, record};

impl Browser {
    pub fn heard(&mut self, name: &str, value: &Value) {
        let view = value.get("view_id").id();
        if name.starts_with("view_") {
            match self.tab_of(view) {
                Some(t) => self.page_says(t, name, value),
                None if name == "view_present_backing_store" => {
                    let back = frames::Back {
                        page: value.get("page_id").id(),
                        id: value.get("bitmap_id").number() as i32,
                    };
                    self.give_back([back]);
                }
                None if name == "view_open_new_view" => self.tell(
                    "destroy_view",
                    record! { view_id: value.get("new_view_id").id() },
                ),
                None => self.refuse(view, name, value),
            }
            return;
        }
        // There is only one engine.
        if let Some(answer) = self.words.spell(0, name, value) {
            if let Some((message, values)) = answer {
                self.tell(message, values);
            }
            return;
        }
        let is_private = value.get("is_private").is("Yes");
        match name {
            "app_open_url_in_new_tab" | "app_open_navigation_in_new_tab" => {
                let source = value
                    .get("source_view_id")
                    .exists()
                    .then(|| value.get("source_view_id").id());
                let is_front = value.get("activate_tab").is("Yes");
                let t = self.beside(source, is_private, is_front);
                self.load(t, value);
                if is_front {
                    self.focus_page(t, "");
                }
            }
            "app_open_url_in_new_window" | "app_open_navigation_in_new_window" => {
                let n = self.open_window(is_private);
                let t = self.open_tab(n, true);
                self.load(t, value);
                self.focus_page(t, "");
            }
            "app_open_url_in_new_tab_from_notification" => {
                let t = self.beside(None, is_private, true);
                self.load(t, value);
            }
            "app_open_new_tab" | "app_open_new_window" | "app_open_urls_in_new_tabs" => {
                for url in value.get("urls").list() {
                    let t = self.beside(None, is_private, true);
                    self.go(t, &url.text());
                }
            }
            "app_open_view_in_new_tab" => {
                let source = value
                    .get("source_view_id")
                    .exists()
                    .then(|| value.get("source_view_id").id());
                let t = self.beside(source, is_private, value.get("activate_tab").is("Yes"));
                self.adopt(t, view, None);
            }
            "app_focus_view_from_notification" => {
                if let Some(t) = self.tab_of(view) {
                    self.show(t);
                }
            }
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let items = vec![(
                    "text/plain;charset=utf-8".to_owned(),
                    value.get("text").text().into_bytes(),
                )];
                self.copy(items, is_primary, "compositor:seat");
            }
            "app_insert_clipboard_item" => {
                let items = exchange::items(value);
                self.copy(items, false, "compositor:seat");
            }
            "app_read_clipboard_text" => self.read_text(value),
            "app_read_clipboard_item" => {
                let request = value.get("request_id").id();
                if let Some(own) = self.copies.iter().find(|c| !c.is_primary) {
                    let found = own
                        .items
                        .iter()
                        .map(|(kind, data)| {
                            exchange::representation(
                                kind.split(';').next().unwrap_or(kind),
                                data.clone(),
                            )
                        })
                        .collect();
                    return self.read_copied(request, String::new(), Vec::new(), found);
                }
                match self.others.iter().rev().find(|o| !o.is_primary) {
                    Some(other) => {
                        let types = other.types.clone();
                        let left = exchange::COPIED
                            .into_iter()
                            .filter(|kind| byo::mime::choose(&types, kind).is_some())
                            .collect();
                        let owner = other.id.clone();
                        self.read_copied(request, owner, left, Vec::new());
                    }
                    None => self.read_copied(request, String::new(), Vec::new(), Vec::new()),
                }
            }
            "app_ask_user_for_download_path" => {
                let request = value.get("request_id").id();
                let path = PathBuf::from(value.get("file").text());
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let id = self.id();
                self.saving.insert(id, request);
                let mut props = vec![
                    val("mode", "save"),
                    val("name", name),
                    val("folder", self.downloads_folder().to_string_lossy()),
                ];
                props.extend(
                    self.windows
                        .last()
                        .map(|(n, _)| val("parent", format!("w-{n}"))),
                );
                self.page(|page| page.put("file-dialog", &format!("save-{id}"), &props));
            }
            "app_display_error_dialog" => {
                let note = [
                    val("app", tr!("Browser")),
                    val("app-id", APP),
                    val("summary", value.get("message").text()),
                ];
                self.page(|page| page.put("notification", "trouble", &note));
            }
            "download_added" | "download_updated" => {
                let mut page = Page::new(());
                self.downloads.is_seen = !self.windows.is_empty();
                let wish = self.downloads.update(value.get("download"), &mut page);
                page.send(&self.out);
                wish.into_iter().for_each(|wish| self.grant(wish));
            }
            "download_removed" => {
                let mut page = Page::new(());
                self.downloads.forget(value.get("id").id(), &mut page);
                page.send(&self.out);
            }
            "request_finished" => self.suggested(value),
            "notification_show" => self.notify(value),
            "notification_close" => {
                let id = value.get("id").id();
                if self.notes.remove(&id).is_some() {
                    self.page(|page| page.remove("notification", &format!("note-{id}")));
                }
            }
            "media_session_update" => self.media(value.get("state")),
            "external_url_resolve_handler" => {
                let request = value.get("request_id").id();
                // Only what is asked about first, in a card
                let handler = self.opener.is_some().then_some(request);
                self.tell("external_url_handler_resolved", record! { request_id: request, handler_id: handler, application_name: "another app", is_ladybird: false });
            }
            "external_url_launch" => {
                let request = value.get("request_id").id();
                self.open_outside(&[val("url", value.get("url").text())], Some(request));
            }
            _ => {
                if let Some((message, values)) = exchange::app_refusal(name, value) {
                    self.tell(message, values);
                }
            }
        }
    }

    pub(super) fn load(&mut self, t: u64, value: &Value) {
        let navigation = value.get("navigation");
        if !navigation.exists() {
            return self.go(t, &value.get("url").text());
        }
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.url = navigation.get("url").text();
            let n = tab.window;
            if let Some(window) = self.window(n) {
                window.expand();
            }
        }
        if self.need_view(t) {
            self.view(
                t,
                "view_load_navigation",
                record! { navigation: navigation.clone() },
            );
        }
    }

    /// Bring a tab to the front, with its window.
    pub(super) fn show(&mut self, t: u64) {
        let Some(n) = self.tabs.get(&t).map(|tab| tab.window) else {
            return;
        };
        self.choose(n, t);
        self.page(|page| page.message("activate", &format!("w-{n}"), &[]));
        self.focus_page(t, "");
    }

    pub(super) fn give_back(&self, all: impl IntoIterator<Item = frames::Back>) {
        for back in all {
            self.tell(
                "release_backing_store",
                record! { page_id: back.page, bitmap_id: back.id },
            );
        }
    }

    pub(super) fn read_text(&mut self, value: &Value) {
        let request = value.get("request_id").id();
        let is_primary = value.get("type").is("Selection");
        if let Some(own) = self.copies.iter().find(|c| c.is_primary == is_primary) {
            let text = own
                .items
                .iter()
                .find(|(kind, _)| kind.starts_with("text/plain"));
            let text = text
                .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
                .unwrap_or_default();
            return self.tell(
                "answer_clipboard_text",
                record! { request_id: request, text: text },
            );
        }
        let other = self
            .others
            .iter()
            .rev()
            .find(|o| o.is_primary == is_primary)
            .map(|o| o.id.clone());
        match other {
            Some(owner) => self.request(
                "paste",
                &owner,
                &[val("type", "text/plain")],
                Asked::Copied { request },
            ),
            None => self.tell(
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
        }
    }

    /// Whatever we don't do needs an answer, too, as something waits for that.
    pub(super) fn refuse(&self, view: u64, name: &str, value: &Value) {
        if let Some((message, values)) = exchange::refusal(view, name, value) {
            self.tell(message, values);
        }
    }

    /// Something about a page that is open
    pub(super) fn page_says(&mut self, t: u64, name: &str, value: &Value) {
        let text = |name: &str| value.get(name).text();
        let n = self.tabs[&t].window;
        let is_private = self.at(n).is_some_and(|w| w.is_private);
        let answer = value.get("answer_id").id();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        match name {
            "view_install_backing_stores" => tab.frames.install(value),
            "view_add_backing_stores" => tab.frames.add(value),
            "view_retire_backing_stores" => tab.frames.retire(value),
            "view_present_backing_store" => {
                let back = tab.frames.present(value);
                self.give_back(back);
            }
            "view_accept_presented_backing_store" => self.new_frame(t, value.get("damage_rect")),
            "view_top_level_navigation_commit" => self.leaves(t, true),
            "view_browser_history_traversal_complete" => {
                if let Some(swipe) = &mut tab.swipe {
                    swipe.arrives(false, Instant::now());
                }
            }
            "view_finish_handling_mouse_event" => {
                let is_free = value.get("result").is("NothingToScroll");
                self.page_has_scrolled(t, value.get("input_id").id(), is_free);
            }
            "view_state_changed" => {
                let state = value.get("state");
                let old = (tab.takes_text(), tab.purpose());
                let before = (
                    tab.url.clone(),
                    tab.title.clone(),
                    tab.is_loading,
                    tab.can_back,
                    tab.can_forward,
                    tab.is_muted,
                    tab.is_audible,
                    tab.zoom,
                );
                tab.learn(state);
                let times = tab.times();
                tab.over.grow(times);
                let after = (
                    tab.url.clone(),
                    tab.title.clone(),
                    tab.is_loading,
                    tab.can_back,
                    tab.can_forward,
                    tab.is_muted,
                    tab.is_audible,
                    tab.zoom,
                );
                let is_other = before.0 != after.0;
                let (was_loading, is_loading) = (before.2, after.2);
                let (takes_text, purpose) = (tab.takes_text(), tab.purpose());
                if is_other && !was_loading && !is_loading {
                    // It has done that by itself, without a new document.
                    self.leaves(t, false);
                }
                if !is_loading && (was_loading || is_other) {
                    self.learn_step(t);
                }
                if old != (takes_text, purpose) {
                    self.page(|page| {
                        page.patch(
                            "view",
                            &format!("page-{t}"),
                            &crate::cards::input(takes_text, purpose),
                        )
                    });
                    // The engine shows the menu before it says what is typed in the field that was pressed.
                    let about = self.tabs.get(&t).and_then(|tab| tab.about.as_ref());
                    if about.is_some_and(|about| about.get("is_editable").flag()) {
                        self.show_context(t);
                    }
                }
                if before != after || old != (takes_text, purpose) {
                    self.draw(n);
                }
                self.go_on_filling(t);
            }
            "view_visited_page" if !is_private => {
                let now = (self.now)();
                self.places.visit(&text("url"), &text("title"), now);
            }
            "view_visited_page_title_change" if !is_private => {
                self.places.rename(&text("url"), &text("title"))
            }
            "view_favicon_change" => {
                let picture = frames::picture(value.get("favicon"));
                let picture = picture.map(|p| std::rc::Rc::new(p.shrink(32)));
                let new = picture.as_ref().map(|p| self.out.lock().upload(p));
                if let Some(tab) = self.tabs.get_mut(&t) {
                    tab.icon_picture = picture;
                }
                let old = self
                    .tabs
                    .get_mut(&t)
                    .and_then(|tab| std::mem::replace(&mut tab.icon, new));
                self.draw(n);
                if let Some(old) = old {
                    self.out.lock().forget(old);
                }
            }
            "view_link_hover" => {
                tab.hint = address::show(&byo_kit::uri::decode(&text("url")));
                self.draw(n);
            }
            "view_link_unhover" => {
                tab.hint.clear();
                self.draw(n);
            }
            "view_page_background_color_change" => {
                let color = value.get("color").id() as u32;
                tab.background = Some(color);
                let props = [val(
                    "background-color",
                    format!("#{:06x}", color & 0xff_ffff),
                )];
                self.page(|page| page.patch("view", &format!("page-{t}"), &props));
            }
            "view_cursor_change" => self.set_cursor(t, value.get("cursor")),
            "view_finish_handling_key_event" => {
                // The page didn't want it.
                if let Some((t, props)) = self.pressed.remove(&value.get("input_id").id())
                    && value.get("event").get("type").is("KeyDown")
                {
                    let seat = get(&props, "seat").unwrap_or_default().to_owned();
                    self.shortcut(self.tabs[&t].window, &props, &seat);
                }
            }
            "view_release_input" => drop(self.pressed.remove(&value.get("input_id").id())),
            "view_find_in_page" => {
                let total = value.get("total_match_count");
                tab.matches = total
                    .exists()
                    .then(|| (value.get("current_match_index").id(), total.id()));
                self.draw(n);
            }
            "view_request_alert" => self.wonder(t, Ask::Alert(text("message"))),
            "view_request_confirm" => self.wonder(t, Ask::Confirm(text("message"))),
            "view_request_prompt" => {
                self.wonder(t, Ask::Prompt(text("message"), text("default_value")))
            }
            "view_request_accept_dialog" => self.decide(t, "yes", ""),
            "view_request_dismiss_dialog" => self.decide(t, "no", ""),
            "view_request_before_unload" => {
                // It is about this page, not the other one.
                self.swipe_back(t);
                self.wonder(t, Ask::Leave(answer));
                self.show(t);
            }
            "view_request_external_url_confirmation" => self.wonder(
                t,
                Ask::Outside {
                    answer,
                    url: text("url"),
                },
            ),
            "view_request_paste_confirmation" => self.wonder(t, Ask::Paste(answer)),
            "view_cancel_paste_confirmation" => {
                self.withdraw(t, |ask| matches!(ask, Ask::Paste(_)))
            }
            "view_request_permission" => {
                let request = value.get("request").clone();
                self.view(
                    t,
                    "view_did_show_permission_prompt",
                    record! { request: request.clone() },
                );
                self.wonder(t, Ask::Permission { answer, request });
            }
            "view_cancel_permission_prompt" => {
                let name = value.get("request").get("name").text();
                self.withdraw(t, |ask| matches!(ask, Ask::Permission { request, .. } if request.get("name").text() == name));
            }
            "view_request_authentication" => self.wonder(
                t,
                Ask::Login {
                    request: value.get("request_id").id(),
                    url: text("url"),
                },
            ),
            "view_cancel_authentication_request" => {
                let id = value.get("request_id").id();
                self.withdraw(
                    t,
                    |ask| matches!(ask, Ask::Login { request, .. } if *request == id),
                );
            }
            "view_request_color_picker" => {
                let color = value.get("current_color").id() & 0xff_ffff;
                self.wonder(t, Ask::Color(format!("#{color:06x}")));
            }
            "view_request_date_picker" => self.wonder(
                t,
                Ask::Date {
                    kind: text("input_type"),
                    value: text("value"),
                },
            ),
            "view_web_content_crashed" => {
                tab.asks.clear();
                tab.is_loading = false;
                self.end_swipe(t);
                self.words.forget(t);
                self.wonder(t, Ask::Crashed);
            }
            "view_request_file_picker" => self.pick_files(t, value),
            "view_request_select_dropdown" => self.pick(t, value),
            "view_close_select_dropdown" => {
                if tab.picking.take().is_some() {
                    self.page(|page| page.remove("popup", &format!("pick-{t}")));
                }
            }
            "view_request_context_menu" => self.context(t, value.get("request")),
            "view_open_new_view" => {
                let hints = value.get("hints");
                let new = match hints.get("popup").flag() {
                    true => {
                        let side = |name: &str, least: f64| {
                            Some(hints.get(name).number())
                                .filter(|s| *s > 0.0)
                                .map(|s| s.clamp(least, 4000.0))
                        };
                        let n = self.open_window(is_private);
                        if let (Some(width), Some(height)) =
                            (side("width", 380.0), side("height", 200.0))
                        {
                            let size = [
                                val("width", format!("{width:.0}")),
                                val("height", format!("{:.0}", height + self.bar_height())),
                            ];
                            self.page(|page| page.patch("app-window", &format!("w-{n}"), &size));
                        }
                        self.open_tab(n, true)
                    }
                    false => self.beside(
                        Some(value.get("view_id").id()),
                        is_private,
                        value.get("activate_tab").is("Yes"),
                    ),
                };
                self.adopt(
                    new,
                    value.get("new_view_id").id(),
                    Some(value.get("new_view_state")),
                );
                self.draw_tab(new);
                self.focus_page(new, "");
            }
            "view_activate_tab" => self.choose(n, t),
            "view_activate_tab_and_window" => self.show(t),
            "view_close" | "view_discard" => self.drop_tab(t),
            "view_selected_text" => {
                if let Some(here) = self.here(t, "") {
                    let all = self.words.selected(&here, value);
                    self.carry_out(t, all, "");
                }
            }
            // It also comes without being asked for, once it was.
            "view_accessibility_tree_received" => {
                let Some(tab) = self.tabs.get_mut(&t).filter(|t| !t.readers.is_empty()) else {
                    return;
                };
                let readers = std::mem::take(&mut tab.readers);
                let zoom = if tab.zoom > 0.1 { tab.zoom } else { 1.0 };
                let tree = contents::Tree::read(value);
                for (seq, node) in readers {
                    let answer = contents::answer(tree.as_ref(), node, zoom);
                    self.out
                        .batch(|em| em.response("page-contents", seq, &answer));
                }
            }
            "view_restore_window" => {
                self.page(|page| page.message("activate", &format!("w-{n}"), &[]))
            }
            "view_maximize_window" => {
                self.page(|page| page.message("maximize", &format!("w-{n}"), &[]))
            }
            "view_minimize_window" => {
                self.page(|page| page.message("minimize", &format!("w-{n}"), &[]))
            }
            "view_fullscreen_window" => {
                self.page(|page| page.message("fullscreen", &format!("w-{n}"), &[]))
            }
            "view_exit_fullscreen_window" => {
                self.page(|page| page.message("unfullscreen", &format!("w-{n}"), &[]))
            }
            "view_show_validation_message" => {
                tab.hint = text("message");
                self.draw(n);
            }
            "view_screen_wake_lock_state_changed" => {
                let is_awake = value.get("state").text() != "Released";
                let prop = if is_awake {
                    flag("keep-awake")
                } else {
                    Prop::remove("keep-awake")
                };
                self.page(|page| page.patch("view", &format!("page-{t}"), &[prop]));
            }
            _ => self.refuse(value.get("view_id").id(), name, value),
        }
    }

    pub(super) fn withdraw(&mut self, t: u64, is_it: impl Fn(&Ask) -> bool) {
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.asks.retain(|ask| !is_it(ask));
        }
        self.draw_tab(t);
    }

    /// A page has drawn something.
    pub(super) fn new_frame(&mut self, t: u64, damage: &Value) {
        let now = Instant::now();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let is_new = tab.past.is_new();
        if let Some(swipe) = &mut tab.swipe
            && swipe.keeps(now)
        {
            swipe.has_frame = true;
            return;
        }
        let is_done = tab.swipe.as_ref().is_some_and(|swipe| swipe.is_done(now));
        self.show_frame(t, Some(damage));
        if is_done {
            self.end_swipe(t);
        }
        if is_new {
            self.learn_step(t);
        }
    }

    /// Without `damage`, all of it may be different.
    pub(super) fn show_frame(&mut self, t: u64, damage: Option<&Value>) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        // The first one is new for the compositor, whatever has changed.
        let damage = damage.filter(|_| tab.has_picture);
        let Some(props) = tab.frames.show(damage) else {
            return;
        };
        let is_new = !std::mem::replace(&mut tab.has_picture, true);
        let (size, ratio) = (tab.frames.size, tab.frames.ratio);
        let is_other = tab.shown.replace((size, ratio)) != Some((size, ratio));
        let id = format!("pixels-{t}");
        let picture = [
            val("class", swipe::PICTURE),
            val("width", format!("{:.2}", f64::from(size.0) / ratio)),
            val("height", format!("{:.2}", f64::from(size.1) / ratio)),
            val("background-image", format!("$buf({id})")),
            val(
                "background-image-source",
                format!("0 0 {} {}", size.0, size.1),
            ),
        ];
        self.page(|page| match is_new {
            true => {
                let props: Vec<Prop> = props
                    .into_iter()
                    .filter(|p| !matches!(p, Prop::Remove { .. }))
                    .collect();
                page.put("buffer", &id, &props);
                page.patch_with("view", &format!("page-{t}"), |page| {
                    page.put("view", &format!("picture-{t}"), &picture)
                });
            }
            false => {
                page.patch("buffer", &id, &props);
                if is_other {
                    // Fingers may move it, which its class says.
                    page.patch("view", &format!("picture-{t}"), &picture[1..]);
                }
            }
        });
        if is_new {
            // There is something in front of it until then.
            self.draw_tab(t);
        }
    }

    pub(super) fn set_cursor(&mut self, t: u64, cursor: &Value) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let own = match cursor {
            Value::Variant(1, image) => {
                frames::cursor(image.get("bitmap")).map(|c| (c, image.get("hotspot").clone()))
            }
            _ => None,
        };
        let had = tab.cursor.is_some();
        let id = format!("pointer-{t}");
        let place = format!("page-{t}");
        match own {
            Some(((props, pixels), hotspot)) => {
                tab.cursor = Some(pixels);
                let at = format!(
                    "$buf({id}) {} {}",
                    hotspot.get("x").number(),
                    hotspot.get("y").number()
                );
                self.page(|page| {
                    page.put("buffer", &id, &props);
                    page.patch("view", &place, &[val("cursor", at)]);
                });
            }
            None => {
                tab.cursor = None;
                let name = keys::cursor(&cursor.text());
                self.page(|page| {
                    page.patch("view", &place, &[val("cursor", name)]);
                    if had {
                        page.remove("buffer", &id);
                    }
                });
            }
        }
    }

    /// An empty view, for what has to be next to something in the page
    pub(super) fn put_spot(&self, t: u64, x: f64, y: f64, width: f64, height: f64) {
        let props = [
            val("class", "absolute pointer-events-none"),
            val("left", format!("{x:.1}")),
            val("top", format!("{y:.1}")),
            val("width", format!("{:.1}", width.max(1.0))),
            val("height", format!("{:.1}", height.max(1.0))),
        ];
        self.page(|page| {
            page.patch_with("view", &format!("page-{t}"), |page| {
                page.put("view", &format!("spot-{t}"), &props)
            })
        });
    }

    pub(super) fn ratio(&self, t: u64) -> f64 {
        self.tabs
            .get(&t)
            .and_then(|tab| self.at(tab.window))
            .map_or(1.0, |w| w.ratio)
    }

    pub(super) fn put_spot_at_caret(&self, t: u64) {
        let ratio = self.ratio(t);
        let ime = self.tabs.get(&t).and_then(|tab| tab.ime.as_ref());
        let caret = ime.map_or(&Value::Empty, |ime| ime.get("caret_rect"));
        let [x, y, width, height] =
            ["x", "y", "width", "height"].map(|name| caret.get(name).number() / ratio);
        self.put_spot(t, x, y, width, height);
    }

    /// The menu of a `select`
    pub(super) fn pick(&mut self, t: u64, value: &Value) {
        let ratio = self.ratio(t);
        let rect = value.get("select_rect");
        let [x, y, width, height] =
            ["x", "y", "width", "height"].map(|name| rect.get(name).number() / ratio);
        self.put_spot(t, x, y, width, height);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let old = tab.picking.replace(value.get("request_id").id());
        let at = [val("at", format!("spot-{t}")), flag("match-width")];
        let is_empty = value.get("items").list().is_empty();
        if is_empty {
            return self.picked(t, None);
        }
        self.page(|page| {
            if old.is_some() {
                page.remove("popup", &format!("pick-{t}"));
            }
            page.put_with("popup", &format!("pick-{t}"), &at, |page| {
                crate::cards::options("", t, value.get("items").list(), page)
            });
        });
    }

    pub(super) fn picked(&mut self, t: u64, id: Option<u32>) {
        let Some(request) = self.tabs.get_mut(&t).and_then(|tab| tab.picking.take()) else {
            return;
        };
        self.view(
            t,
            "view_select_dropdown_closed",
            record! { request_id: request, selected_item_id: id },
        );
        self.page(|page| page.remove("popup", &format!("pick-{t}")));
    }

    pub(super) fn pick_files(&mut self, t: u64, value: &Value) {
        if self.picking.is_some() {
            return self.view(t, "view_file_picker_closed", record! {});
        }
        self.picking = Some(t);
        let mut props = vec![
            val("mode", "open"),
            val("parent", format!("w-{}", self.tabs[&t].window)),
        ];
        if value.get("allow_multiple_files").is("Yes") {
            props.push(flag("multiple"));
        }
        props.extend(exchange::filters(value).map(|f| val("filters", f)));
        self.page(|page| page.put("file-dialog", "pick", &props));
    }

    pub(super) fn picked_files(&mut self, paths: &str) {
        self.page(|page| page.remove("file-dialog", "pick"));
        let Some(t) = self.picking.take() else {
            return;
        };
        let files = exchange::chosen_files(paths);
        self.view(
            t,
            "view_file_picker_closed",
            record! { selected_files: files },
        );
    }

    pub(super) fn context(&mut self, t: u64, request: &Value) {
        self.release_navigations(t);
        let ratio = self.ratio(t);
        let [x, y] =
            ["x", "y"].map(|name| request.get("widget_position").get(name).number() / ratio);
        self.put_spot(t, x, y, 1.0, 1.0);
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        tab.about = Some(request.clone());
        self.show_context(t);
    }

    pub(super) fn show_context(&mut self, t: u64) {
        let about = self.tabs.get(&t).and_then(|tab| tab.about.clone());
        let Some((request, here)) = about.zip(self.here(t, "")) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        if let Some(wants) = tab.over.takes_menu(&mut tab.fingers, &request) {
            return self.carry(t, wants);
        }
        if tab.fingers.delays(&request) {
            return;
        }
        let words = self.words.menu(&here, &request);
        let at = [val("at", format!("spot-{t}"))];
        self.page(|page| {
            page.put_with("popup", &format!("context-{t}"), &at, |page| {
                draw::context(self, t, &request, &words, page)
            })
        });
    }

    /// The engine keeps what it needs for the links in a menu until they are used, or not.
    pub(super) fn release_navigations(&mut self, t: u64) {
        let Some(about) = self.tabs.get_mut(&t).and_then(|tab| tab.about.take()) else {
            return;
        };
        for name in ["link_navigation", "navigation"] {
            let navigation = about.get(name);
            if navigation.exists() {
                self.tell(
                    "release_held_source_of_navigation",
                    record! { navigation_id: navigation.get("navigation_id").text() },
                );
            }
        }
    }
}
