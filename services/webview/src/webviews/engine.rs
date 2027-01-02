//! What the engine says about pages, and what is shown of them.

use std::path::PathBuf;
use std::time::Instant;

use byo::Prop;
use byo_kit::out::{base64, flag, val};
use byo_kit::page::Page;
use byo_kit::text_tools::{self, Item as MenuItem};
use byo_kit::tr;

use super::{ICON, Opened, WebViews, menu};
use crate::asks::Ask;
use crate::contents::{self, Tree};
use crate::exchange::{self};
use crate::url::Url;
use crate::view::{Trouble, View};
use crate::wire::Value;
use crate::{address, cards, frames, html, keys, record};

impl WebViews {
    pub fn heard(&mut self, run: u64, name: &str, value: &Value) {
        let Some(at) = self.hubs.iter().position(|h| h.run == run) else {
            return;
        };
        let hub = self.hubs[at].number;
        if name.starts_with("view_") {
            let page = value.get("view_id").id();
            if let Some(n) = self.view_of(hub, page) {
                self.page_says(n, name, value);
                return self.settle(n);
            }
            let mut opened = self.opened.values_mut();
            if let Some(opened) = opened.find(|o| (o.hub, o.view) == (hub, page)) {
                if name == "view_state_changed" {
                    opened.state = value.get("state").clone();
                }
                return opened.said.push((name.to_owned(), value.clone()));
            }
            match name {
                "view_present_backing_store" => {
                    let (page, id) = (value.get("page_id").id(), value.get("bitmap_id").id());
                    let values = record! { page_id: page, bitmap_id: id as i32 };
                    self.tell(hub, "release_backing_store", values);
                }
                "view_open_new_view" => {
                    let new = value.get("new_view_id").id();
                    self.tell(hub, "destroy_view", record! { view_id: new });
                }
                _ => {
                    if let Some((message, values)) = exchange::refusal(page, name, value) {
                        self.tell(hub, message, values);
                    }
                }
            }
            return;
        }
        if let Some(answer) = self.words.spell(hub, name, value) {
            if let Some((message, values)) = answer {
                self.tell(hub, message, values);
            }
            return;
        }
        if self.hubs[at].place.is_document() {
            return self.document_says(hub, name, value);
        }
        let request = value.get("request_id").id();
        match name {
            "app_open_url_in_new_tab"
            | "app_open_navigation_in_new_tab"
            | "app_open_url_in_new_window"
            | "app_open_navigation_in_new_window"
            | "app_open_url_in_new_tab_from_notification" => {
                let url = match value.get("navigation") {
                    navigation if navigation.exists() => navigation.get("url"),
                    _ => value.get("url"),
                };
                let source = value.get("source_view_id");
                let source = source.exists().then(|| self.view_of(hub, source.id()));
                let place = self.hubs[at].place.clone();
                let n = source.flatten();
                let n = n.or_else(|| self.views_of(&place).first().copied());
                if let Some(n) = n {
                    self.link(n, &url.text(), "window");
                }
            }
            "app_open_view_in_new_tab" => {
                let page = value.get("view_id").id();
                self.tell(hub, "destroy_view", record! { view_id: page });
            }
            "app_focus_view_from_notification" => {
                if let Some(n) = self.view_of(hub, value.get("view_id").id()) {
                    self.offer(n, "raise", &[]);
                }
            }
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let text = value.get("text").text().into_bytes();
                let seat = self.seat_of(hub);
                self.copy(vec![(exchange::PLAIN.into(), text)], is_primary, &seat);
            }
            "app_insert_clipboard_item" => {
                let seat = self.seat_of(hub);
                self.copy(exchange::items(value), false, &seat);
            }
            "app_read_clipboard_text" => self.read_text(hub, value),
            "app_read_clipboard_item" => self.read_items(hub, value),
            "app_ask_user_for_download_path" => {
                let path = PathBuf::from(value.get("file").text());
                let name = path.file_name();
                let name = name
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let id = self.id();
                self.saving.insert(id, (hub, request));
                let folder = exchange::downloads_folder();
                let mut props = vec![
                    val("mode", "save"),
                    val("name", name),
                    val("folder", folder.to_string_lossy()),
                ];
                let window = self.hub(hub).and_then(|h| h.window.clone());
                props.extend(window.map(|w| val("parent", w)));
                self.page(|page| page.put("file-dialog", &format!("save-{id}"), &props));
            }
            "download_added" | "download_updated" => {
                let mut page = Page::new(());
                let wish = self.hubs[at]
                    .downloads
                    .update(value.get("download"), &mut page);
                page.send(&self.out);
                wish.into_iter().for_each(|wish| self.grant(hub, wish));
            }
            "download_removed" => {
                let mut page = Page::new(());
                self.hubs[at]
                    .downloads
                    .forget(value.get("id").id(), &mut page);
                page.send(&self.out);
            }
            "notification_show" => self.notify(at, value),
            "notification_close" => {
                let id = value.get("id").id();
                if self.hubs[at].notes.remove(&id) {
                    let id = self.hubs[at].id(&format!("note-{id}"));
                    self.page(|page| page.remove("notification", &id));
                }
            }
            "media_session_update" => self.media(at, value.get("state")),
            "external_url_resolve_handler" => {
                // Only what is asked about first, in a card
                let is_ours = html::own_link_of(&value.get("url").text()).is_some();
                let handler = (is_ours || self.opener.is_some()).then_some(request);
                self.tell(
                    hub,
                    "external_url_handler_resolved",
                    record! { request_id: request, handler_id: handler, application_name: "another app", is_ladybird: false },
                );
            }
            "external_url_launch" => {
                let props = [val("url", value.get("url").text())];
                self.open_outside(&props, Some((hub, request)));
            }
            _ => {
                if let Some((message, values)) = exchange::app_refusal(name, value) {
                    self.tell(hub, message, values);
                }
            }
        }
    }

    /// A document can only be read, and what is in it copied. Everything else is refused.
    pub(super) fn document_says(&mut self, hub: u64, name: &str, value: &Value) {
        let request = value.get("request_id").id();
        let (message, values) = match name {
            // This is how we get to know about links, see `html.rs`.
            "external_url_resolve_handler" => {
                let is_ours = html::link_of(&value.get("url").text()).is_some();
                let handler = is_ours.then_some(request);
                (
                    "external_url_handler_resolved",
                    record! { request_id: request, handler_id: handler, application_name: "the app", is_ladybird: false },
                )
            }
            "external_url_launch" => (
                "external_url_launched",
                record! { request_id: request, launched: false },
            ),
            "app_set_clipboard_text" => {
                let is_primary = value.get("type").is("Selection");
                let text = value.get("text").text().into_bytes();
                let seat = self.seat_of(hub);
                return self.copy(vec![(exchange::PLAIN.into(), text)], is_primary, &seat);
            }
            "app_insert_clipboard_item" => {
                let seat = self.seat_of(hub);
                return self.copy(exchange::items(value), false, &seat);
            }
            "app_read_clipboard_text" => (
                "answer_clipboard_text",
                record! { request_id: request, text: "" },
            ),
            "app_read_clipboard_item" => (
                "answer_clipboard_item",
                record! { request_id: request, item: record! {} },
            ),
            "app_ask_user_for_download_path" => {
                ("answer_download_path", record! { request_id: request })
            }
            "download_added" => (
                "cancel_download",
                record! { id: value.get("download").get("id").id() },
            ),
            "app_open_view_in_new_tab" => (
                "destroy_view",
                record! { view_id: value.get("view_id").id() },
            ),
            _ => match exchange::app_refusal(name, value) {
                Some(refusal) => refusal,
                None => return,
            },
        };
        self.tell(hub, message, values);
    }

    /// Someone has followed a link that isn't opened here. Only addresses that are for others are told.
    pub(super) fn link(&mut self, n: u64, url: &str, reason: &str) {
        let is_fine =
            Url::parse(url).is_some() || ["mailto:", "tel:"].iter().any(|s| url.starts_with(s));
        if is_fine {
            let seat = self.views.get(&n).and_then(|v| v.seat.clone());
            let mut props = vec![val("url", url), val("reason", reason)];
            props.extend(seat.map(|s| val("seat", s)));
            self.offer(n, "link", &props);
        }
    }

    /// Something about a page that has a view
    pub(super) fn page_says(&mut self, n: u64, name: &str, value: &Value) {
        let text = |name: &str| value.get(name).text();
        let answer = value.get("answer_id").id();
        let request = value.get("request_id").id();
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let is_document = view.place.is_document();
        match name {
            "view_install_backing_stores" => view.frames.install(value),
            "view_add_backing_stores" => view.frames.add(value),
            "view_retire_backing_stores" => view.frames.retire(value),
            "view_present_backing_store" => {
                let back = view.frames.present(value);
                self.give_back(n, back);
            }
            "view_accept_presented_backing_store" => self.show_frame(n, value.get("damage_rect")),
            "view_navigation_load_start" => self.starts(n, &text("url")),
            "view_state_changed" => {
                let could_change = view.takes_text();
                self.learn(n, value.get("state"));
                let view = self.views.get(&n);
                // The engine shows the menu before it says what is typed in the field that was pressed.
                let about = view.and_then(|v| v.about.as_ref());
                if about.is_some_and(|about| about.get("is_editable").flag())
                    && view.is_some_and(|v| v.takes_text() != could_change)
                {
                    self.show_context(n);
                }
            }
            "view_selected_text" => {
                let seat = view.seat.clone().unwrap_or_default();
                if let Some(here) = self.here(n, &seat) {
                    let all = self.words.selected(&here, value);
                    self.carry_out(n, all, &seat);
                }
            }
            // It also comes without being asked for, once it was.
            "view_accessibility_tree_received" if !view.readers.is_empty() => {
                let (readers, zoom) = (std::mem::take(&mut view.readers), view.times());
                let tree = Tree::read(value);
                for (seq, node) in readers {
                    let answer = contents::answer(tree.as_ref(), node, zoom);
                    self.out
                        .batch(|em| em.response("page-contents", seq, &answer));
                }
            }
            "view_favicon_change" => {
                let picture = frames::picture(value.get("favicon"));
                let data = picture.and_then(|p| p.shrink(ICON).to_png());
                let data = data.map(|d| base64(&d)).unwrap_or_default();
                self.offer(n, "icon", &[val("data", data)]);
            }
            "view_link_hover" => {
                let url = text("url");
                let url = view.link_of(&url).unwrap_or(url);
                self.offer(n, "hover", &[val("url", url)]);
            }
            "view_link_unhover" => {
                self.offer(n, "hover", &[]);
            }
            "view_page_background_color_change" => {
                view.background = Some(value.get("color").id() as u32);
            }
            "view_cursor_change" => self.set_cursor(n, value.get("cursor")),
            "view_finish_handling_key_event" => {
                // The page didn't want it.
                if let Some((n, props)) = self.pressed.remove(&value.get("input_id").id())
                    && value.get("event").get("type").is("KeyDown")
                {
                    self.offer(n, "key", &props);
                }
            }
            "view_release_input" => drop(self.pressed.remove(&value.get("input_id").id())),
            "view_find_in_page" => {
                let total = value.get("total_match_count");
                let props = match total.exists() {
                    true => vec![
                        val("at", value.get("current_match_index").id().to_string()),
                        val("total", total.id().to_string()),
                    ],
                    false => Vec::new(),
                };
                self.offer(n, "found", &props);
            }
            "view_request_external_url_confirmation"
                if is_document || view.link_of(&text("url")).is_some() =>
            {
                if let Some(url) = view.link_of(&text("url")) {
                    self.link(n, &url, "document");
                }
                self.view(
                    n,
                    "view_answer",
                    record! { answer_id: answer, answer: false },
                );
            }
            "view_web_content_crashed" => {
                view.asks.clear();
                view.is_loading = false;
                self.words.forget(n);
                self.wonder(n, Ask::Crashed);
            }
            "view_request_alert" => self.wonder(n, Ask::Alert(text("message"))),
            "view_request_confirm" => self.wonder(n, Ask::Confirm(text("message"))),
            "view_request_prompt" => {
                self.wonder(n, Ask::Prompt(text("message"), text("default_value")))
            }
            "view_request_accept_dialog" => self.decide(n, "yes", ""),
            "view_request_dismiss_dialog" => self.decide(n, "no", ""),
            "view_request_before_unload" => {
                self.offer(n, "asks", &[]);
                self.wonder(n, Ask::Leave(answer));
            }
            "view_request_external_url_confirmation" => self.wonder(
                n,
                Ask::Outside {
                    answer,
                    url: text("url"),
                },
            ),
            "view_request_paste_confirmation" => self.wonder(n, Ask::Paste(answer)),
            "view_cancel_paste_confirmation" => {
                view.asks.retain(|ask| !matches!(ask, Ask::Paste(_)));
            }
            "view_request_permission" => {
                let request = value.get("request").clone();
                self.view(
                    n,
                    "view_did_show_permission_prompt",
                    record! { request: request.clone() },
                );
                self.wonder(n, Ask::Permission { answer, request });
            }
            "view_cancel_permission_prompt" => {
                let name = value.get("request").get("name").text();
                view.asks.retain(|ask| {
                    !matches!(ask, Ask::Permission { request, .. } if request.get("name").text() == name)
                });
            }
            "view_request_authentication" => self.wonder(
                n,
                Ask::Login {
                    request,
                    url: text("url"),
                },
            ),
            "view_cancel_authentication_request" => {
                view.asks
                    .retain(|ask| !matches!(ask, Ask::Login { request: id, .. } if *id == request));
            }
            "view_request_color_picker" => {
                let color = value.get("current_color").id() & 0xff_ffff;
                self.wonder(n, Ask::Color(format!("#{color:06x}")));
            }
            "view_request_date_picker" => self.wonder(
                n,
                Ask::Date {
                    kind: text("input_type"),
                    value: text("value"),
                },
            ),
            "view_request_file_picker" if is_document => {
                self.view(n, "view_file_picker_closed", record! {});
            }
            "view_request_file_picker" => {
                let mut props = vec![val("mode", "open")];
                props.extend(view.settings.window.as_deref().map(|w| val("parent", w)));
                if value.get("allow_multiple_files").is("Yes") {
                    props.push(flag("multiple"));
                }
                props.extend(exchange::filters(value).map(|f| val("filters", f)));
                view.has_dialog = true;
                self.page(|page| page.put("file-dialog", &format!("files-{n}"), &props));
            }
            "view_request_select_dropdown" => self.pick(n, value),
            "view_close_select_dropdown" => {
                if view.picking.take().is_some() {
                    self.page(|page| page.remove("popup", &format!("pick-{n}")));
                }
            }
            "view_request_context_menu" => self.context(n, value.get("request")),
            "view_open_new_view" => self.open_beside(n, value),
            "view_close" | "view_discard" => self.tell_app(n, "close", &[]),
            "view_activate_tab" | "view_activate_tab_and_window" | "view_restore_window" => {
                self.offer(n, "raise", &[]);
            }
            "view_fullscreen_window" => {
                if is_document || !self.offer(n, "fullscreen", &[flag("on")]) {
                    self.view(n, "view_deny_fullscreen_window", record! {});
                }
            }
            "view_exit_fullscreen_window" => {
                self.offer(n, "fullscreen", &[]);
            }
            "view_screen_wake_lock_state_changed" => {
                view.is_awake = value.get("state").text() != "Released";
            }
            _ => {
                let page = value.get("view_id").id();
                if let (Some((message, values)), Some(hub)) =
                    (exchange::refusal(page, name, value), self.hub_of(n))
                {
                    hub.tell(message, values);
                }
            }
        }
    }

    /// Whether the page of a view may go there
    pub(super) fn may_go(view: &View, url: &str) -> bool {
        let settings = &view.settings;
        let Some(url) = Url::parse(url) else {
            // `about:` and `data:`, which is also what the engine calls a document
            return !url.starts_with("file:");
        };
        if settings.is_untrusted {
            return false;
        }
        // One that the first page isn't in makes no sense.
        let first = Url::parse(&settings.url);
        let is_right = |scope: &&Url| first.is_none_or(|first| first.is_within(scope));
        let scope = settings.scope.as_ref().filter(is_right);
        scope.is_none_or(|scope| url.is_within(scope))
    }

    /// A page begins to load. This is the only thing that the engine says before it does, so it is stopped then.
    pub(super) fn starts(&mut self, n: u64, url: &str) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        if Self::may_go(view, url) {
            view.refused.clear();
            return;
        }
        url.clone_into(&mut view.refused);
        let is_document = view.settings.is_untrusted;
        self.view(n, "view_stop_loading", record! {});
        match is_document {
            // Links in documents never get here, so this is something else, and isn't told as one.
            true => tracing::warn!("a document wanted to open another page"),
            false => self.link(n, url, "scope"),
        }
    }

    pub(super) fn learn(&mut self, n: u64, state: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let old = view.url.clone();
        view.learn(state);
        view.over.grow(view.times());
        // The address of a document is none, as far as the app is concerned.
        if view.settings.html.is_some() && Url::parse(&view.url).is_none() {
            view.url.clear();
        }
        if view.url == old {
            return;
        }
        let url = view.url.clone();
        if Self::may_go(view, &url) {
            return self.keep(n);
        }
        // It is there already, such as after being sent on by another page.
        let is_new = std::mem::replace(&mut view.refused, url.clone()) != url;
        let (is_document, can_back) = (view.settings.is_untrusted, view.can_back);
        view.url = old;
        if is_document {
            return self.load(n);
        }
        if is_new {
            self.link(n, &url, "scope");
        }
        match can_back {
            true => self.view(
                n,
                "view_traverse_the_history_by_delta",
                record! { delta: -1 },
            ),
            // The first page has sent us on. It would do that again.
            false => {
                self.view(n, "view_stop_loading", record! {});
                let text = tr!(
                    "This website redirects to {site}, which can’t be opened here.",
                    site = address::site(&url)
                );
                if let Some(view) = self.views.get_mut(&n) {
                    view.trouble = Some(Trouble::Failed(text));
                }
            }
        }
    }

    /// A page has opened another one.
    pub(super) fn open_beside(&mut self, n: u64, value: &Value) {
        let page = value.get("new_view_id").id();
        let state = value.get("new_view_state");
        let url = state.get("url").text();
        let hub = self.hub_of(n).map(|h| h.number).unwrap_or_default();
        let is_document = self.views.get(&n).is_some_and(|v| v.place.is_document());
        let hints = value.get("hints");
        let id = self.id();
        let mut props = vec![val("page", id.to_string()), val("url", &*url)];
        props.extend(hints.get("popup").flag().then(|| flag("popup")));
        for name in ["width", "height"] {
            let side = hints.get(name).number();
            props.extend((side > 0.0).then(|| val(name, side.to_string())));
        }
        if !is_document && self.offer(n, "window", &props) {
            let opened = Opened {
                hub,
                view: page,
                state: state.clone(),
                since: Instant::now(),
                said: Vec::new(),
            };
            self.opened.insert(id, opened);
            return;
        }
        self.tell(hub, "destroy_view", record! { view_id: page });
        if !is_document {
            self.link(n, &url, "window");
        }
    }

    pub(super) fn show_frame(&mut self, n: u64, damage: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        // The first one is new for the compositor, whatever has changed.
        let Some(props) = view.frames.show(view.has_picture.then_some(damage)) else {
            return;
        };
        let is_new = !std::mem::replace(&mut view.has_picture, true);
        let id = view.pixels();
        self.page(|page| match is_new {
            true => {
                let is_set = |p: &Prop| !matches!(p, Prop::Remove { .. });
                let props: Vec<Prop> = props.into_iter().filter(is_set).collect();
                page.put("buffer", &id, &props);
            }
            false => page.patch("buffer", &id, &props),
        });
    }

    pub(super) fn set_cursor(&mut self, n: u64, cursor: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let own = match cursor {
            Value::Variant(1, image) => {
                frames::cursor(image.get("bitmap")).map(|c| (c, image.get("hotspot").clone()))
            }
            _ => None,
        };
        let id = format!("pointer-{n}");
        match own {
            Some(((props, pixels), hotspot)) => {
                view.drawn_cursor = Some(pixels);
                let side = |name| hotspot.get(name).number();
                view.cursor = format!("$buf({id}) {} {}", side("x"), side("y"));
                self.page(|page| page.put("buffer", &id, &props));
            }
            None => {
                keys::cursor(&cursor.text()).clone_into(&mut view.cursor);
                if view.drawn_cursor.take().is_some() {
                    self.settle(n);
                    self.page(|page| page.remove("buffer", &id));
                }
            }
        }
    }

    pub(super) fn wonder(&mut self, n: u64, ask: Ask) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        // Nobody is asked anything by a document. If it has crashed, though, someone should know.
        if view.place.is_document() && !matches!(ask, Ask::Crashed) {
            if let Some((message, values)) = ask.answer("no", &[]) {
                self.view(n, message, values);
            }
            return;
        }
        view.asks.push_back(ask);
        // Others may be typing elsewhere.
        if let Some(seat) = view.seat.clone().filter(|_| view.asks.len() == 1) {
            self.settle(n);
            self.focus(n, &seat);
        }
    }

    /// Someone has pressed a button of the card in front of a page.
    pub(super) fn decide(&mut self, n: u64, button: &str, seat: &str) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        let Some(ask) = view.asks.pop_front() else {
            return;
        };
        let typed = std::mem::take(&mut view.typed);
        let fields = ask.fields().into_iter().enumerate();
        let fields = fields.map(|(i, (_, value, _))| typed.get(&i).cloned().unwrap_or(value));
        let fields: Vec<String> = fields.collect();
        let has_html = view.settings.html.is_some();
        match (&ask, button) {
            (Ask::Crashed, "yes") if has_html => self.load(n),
            (Ask::Crashed, "yes") => self.view(n, "view_reload", record! { bypass_cache: "No" }),
            (Ask::Crashed, _) => self.tell_app(n, "close", &[]),
            // Whoever has tried to close it again while it was open can start over.
            (Ask::Leave(_), "no") => drop(self.offer(n, "asks", &[])),
            _ => {}
        }
        if let Some((name, values)) = ask.answer(button, &fields) {
            self.view(n, name, values);
        }
        self.settle(n);
        if !seat.is_empty() {
            self.focus(n, seat);
        }
    }

    /// The menu of a `select`
    pub(super) fn pick(&mut self, n: u64, value: &Value) {
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.set_spot(value.get("select_rect"));
        let had_menu = view.picking.replace(value.get("request_id").id()).is_some();
        let items = value.get("items").list();
        if items.is_empty() || view.place.is_document() {
            return self.picked(n, None);
        }
        self.settle(n);
        let at = [val("at", format!("spot-{n}")), flag("match-width")];
        self.page(|page| {
            if had_menu {
                page.remove("popup", &format!("pick-{n}"));
            }
            page.put_with("popup", &format!("pick-{n}"), &at, |page| {
                cards::options("", n, items, page)
            });
        });
    }

    pub(super) fn picked(&mut self, n: u64, id: Option<u32>) {
        let request = self.views.get_mut(&n).and_then(|v| v.picking.take());
        if let Some(request) = request {
            self.view(
                n,
                "view_select_dropdown_closed",
                record! { request_id: request, selected_item_id: id },
            );
            self.page(|page| page.remove("popup", &format!("pick-{n}")));
        }
    }

    pub(super) fn context(&mut self, n: u64, request: &Value) {
        self.release_navigations(n);
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        view.set_spot(request.get("widget_position"));
        view.about = Some(request.clone());
        self.settle(n);
        self.show_context(n);
    }

    pub(super) fn show_context(&mut self, n: u64) {
        let about = self.views.get(&n).and_then(|v| v.about.clone());
        let Some((request, here)) = about.zip(self.here(n, "")) else {
            return;
        };
        let Some(view) = self.views.get_mut(&n) else {
            return;
        };
        if let Some(wants) = view.over.takes_menu(&mut view.fingers, &request) {
            return self.carry(n, wants);
        }
        if view.fingers.delays(&request) {
            return;
        }
        let [first, last] = self.words.menu(&here, &request);
        let items = menu(&self.views[&n], &request);
        let selected = request.get("selected_text").text();
        let can_search = self.opener.is_some()
            && !here.is_private
            && !request.get("is_editable").flag()
            && !selected.trim().is_empty();
        let search = can_search.then(|| {
            let words = selected.split_whitespace().collect::<Vec<_>>().join(" ");
            let words = byo_kit::page::cut(&words, 24);
            MenuItem::new("search", tr!("Search the Web for “{words}”", words))
        });
        let id_of = |name: &str| format!("ctx-{name}-{n}");
        let at = [val("at", format!("spot-{n}"))];
        self.page(|page| {
            page.put_with("popup", &format!("context-{n}"), &at, |page| {
                text_tools::draw(page, &first, &id_of);
                for (i, group) in items.iter().enumerate() {
                    if i > 0 {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("ctx-line-{i}-{n}"), &line);
                    }
                    for (name, label) in group {
                        let props = [val("label", *label)];
                        page.put("menu-item", &format!("ctx-{name}-{n}"), &props);
                    }
                }
                text_tools::draw(page, search.as_slice(), &id_of);
                text_tools::draw(page, &last, &id_of);
            })
        });
    }

    /// The engine keeps what it needs for the links in a menu until they are used, or not.
    pub(super) fn release_navigations(&mut self, n: u64) {
        let Some(about) = self.views.get_mut(&n).and_then(|v| v.about.take()) else {
            return;
        };
        for name in ["link_navigation", "navigation"] {
            let navigation = about.get(name);
            if navigation.exists()
                && let Some(hub) = self.hub_of(n)
            {
                hub.tell(
                    "release_held_source_of_navigation",
                    record! { navigation_id: navigation.get("navigation_id").text() },
                );
            }
        }
    }
}
