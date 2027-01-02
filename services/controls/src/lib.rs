//! BYO/OS Controls Daemon
//!
//! Claims `button`, `checkbox`, and `slider` types. Expands them into
//! compositor-native `view`/`text` primitives. Handles pointer events
//! for hover/press visual states and synthesizes semantic events
//! (`press`, `change`, `input`) for apps.

mod alert;
mod aria;
mod bars;
mod bottom;
mod customize;
mod dialogs;
mod expand;
mod fit;
mod forms;
mod keys;
mod list;
mod menus;
mod native;
mod native_bars;
mod phone;
mod pointer;
mod refresh;
mod reorder;
mod rows;
mod scrolling;
mod select;
mod sidebars;
mod signs;
mod slide;
mod small;
mod sources;
mod state;
mod tabs;
mod toolbar;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::rc::Rc;

use byo::emitter::Emitter;
use byo::parser::parse;
use byo::pipes::Io;
use byo::protocol::{Command, EventKind, MessageKind, Prop, RequestKind};
use byo::scanner::{Handler, Scanner};
use byo::{byo_read_props, byo_write};
use byo_kit::localized::second;
use byo_kit::mirror;
use byo_kit::native::Native;
use tracing::{debug, info};

use crate::alert::Alerts;
use crate::bars::{Answer, Bars};
use crate::bottom::Target;
use crate::expand::{
    expand_button, expand_checkbox, expand_scroll_view, expand_scrollbar, expand_slider,
    patch_button_state, patch_checkbox_state, patch_scroll_view_state, patch_scrollbar_state,
    patch_second, patch_slider_state,
};
use crate::forms::Forms;
use crate::list::Lists;
use crate::menus::Menus;
use crate::pointer::is_primary_button;
use crate::refresh::Pulls;
use crate::rows::Rows;
use crate::scrolling::{AGAIN, mark_bars};
use crate::select::Selects;
use crate::sidebars::Sidebars;
use crate::small::{Looks, Smalls};
use crate::sources::Sources;
use crate::state::{ControlKind, ControlState, Daemon, KindState, number};
use crate::tabs::Tabs;

/// What is written while commands are handled. It goes out in one piece after them, instead of one
/// for each line, as there can be hundreds of expansions.
#[derive(Clone, Default)]
struct Gathered(Rc<RefCell<Vec<u8>>>);

impl Write for Gathered {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Gathered {
    fn send(&self, out: &mut dyn Write) -> io::Result<()> {
        let data = self.0.take();
        out.write_all(&data)?;
        out.flush()
    }
}

/// Stdin handler that dispatches BYO commands to the daemon.
struct StdinHandler {
    daemon: Daemon,
    lists: Lists,
    selects: Selects,
    forms: Forms,
    smalls: Smalls,
    rows: Rows,
    alerts: Alerts,
    bars: Bars,
    sidebars: Sidebars,
    sources: Sources,
    tabs: Tabs,
    pulls: Pulls,
    menus: Menus,
    /// The second language of labels, and which have one
    second: (String, String),
    /// The language and so on that everything was drawn in
    written: byo_kit::formats::Since,
    /// Which controls are widgets of the platform
    native: Native,
    /// Which of those with something in them the platform has
    containers: Vec<&'static str>,
    /// A toolbar was drawn since we have last looked whether it needs a button for them.
    /// Whether scroll bars are always there, next to what they scroll
    has_fixed_bars: bool,
    /// Where they then have buttons, if they have some: `ends` or `together`
    arrows: Option<String>,
    /// Whether the scroll bars that go up and down are at the left
    has_left_bars: bool,
    stdout: Box<dyn Write>,
}

impl Handler for StdinHandler {
    fn on_byo(&mut self, payload: &[u8]) {
        let payload_str = match std::str::from_utf8(payload) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("invalid UTF-8 in payload: {e}");
                return;
            }
        };
        let commands = match parse(payload_str) {
            Ok(cmds) => cmds,
            Err(e) => {
                tracing::warn!("parse error: {e}");
                return;
            }
        };

        let gone = commands.iter().filter_map(|c| match c {
            Command::Destroy { id, .. } => Some(id.as_ref()),
            _ => None,
        });
        if let Err(e) = self.tabs.forget(&mut self.stdout, gone) {
            tracing::warn!("can't write: {e}");
        }
        self.menus.learn(&commands);
        byo_kit::formats::hear(&commands);
        if self.written.has_changed()
            && let Err(e) = self.ask_for_containers()
        {
            tracing::warn!("can't write: {e}");
        }
        for cmd in commands {
            if let Err(e) = self.dispatch(cmd) {
                tracing::warn!("dispatch error: {e}");
            }
        }
        if let Err(e) = self.update_phone() {
            tracing::warn!("can't write: {e}");
        }
        let result = self.tabs.redraw_old(&mut self.stdout);
        if let Err(e) = result.and_then(|()| self.tabs.tell_actions(&mut self.stdout)) {
            tracing::warn!("can't write: {e}");
        }
    }
}

impl StdinHandler {
    fn new(stdout: impl Write + 'static) -> Self {
        Self {
            second: Default::default(),
            daemon: Daemon::new(),
            lists: Lists::default(),
            selects: Selects::default(),
            forms: Forms::default(),
            smalls: Smalls::default(),
            rows: Rows::default(),
            alerts: Alerts::default(),
            bars: Bars::default(),
            sidebars: Sidebars::default(),
            sources: Sources::default(),
            tabs: Tabs::default(),
            pulls: Pulls::default(),
            menus: Menus::default(),
            written: byo_kit::formats::Since::now(),
            native: Native::default(),
            containers: Vec::new(),
            has_fixed_bars: false,
            arrows: None,
            has_left_bars: false,
            stdout: Box::new(stdout),
        }
    }

    fn dispatch(&mut self, cmd: Command) -> io::Result<()> {
        if byo_kit::device::learn_screen(&cmd) {
            return Ok(());
        }
        if self.native.learn(&cmd) {
            self.redraw_native()?;
        }
        match cmd {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                self.handle_expand(seq, &targets, &props)?;
            }
            Command::Request { kind, seq, .. } => {
                let error = [Prop::val("error", "unhandled")];
                Emitter::new(&mut self.stdout)
                    .frame(|em| em.response(kind.as_str(), seq, &error))?;
            }
            // Whether this still runs.
            Command::Event { kind, seq, .. } if kind.as_str() == "ping" => {
                Emitter::new(&mut self.stdout).frame(|em| byo_write!(em, !ack ping {seq}))?;
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                // All controls count from where lines begin.
                self.handle_event(&kind, seq, &id, &mirror::event(&props))?;
            }
            Command::Ack { kind, seq, .. } if kind.as_str() == "range" => {
                self.lists.answered(&mut self.stdout, seq)?;
            }
            Command::Ack { kind, seq, props } if kind.as_str() == "navigate" => {
                self.sidebars.answered(&mut self.stdout, seq, &props)?;
            }
            Command::Message {
                kind: kind @ (MessageKind::ScrollTo | MessageKind::ScrollBy),
                target,
                props,
                ..
            } => {
                self.handle_scroll_message(&kind, &target, &props)?;
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "scrolled" => {
                self.on_scrolled_message(&target, &props)?;
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(kind.as_str(), "select" | "reveal" | "focus") => {
                let kind = kind.as_str();
                let is_source = self
                    .sources
                    .message(&mut self.stdout, kind, &target, &props)?;
                if !is_source {
                    self.lists
                        .message(&mut self.stdout, kind, &target, &props)?;
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "toggle" => {
                self.sidebars
                    .toggle(&mut self.stdout, &mut self.daemon, &target, &props)?;
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "customize" => {
                self.bars
                    .customize(&mut self.stdout, &mut self.daemon, &target, &props)?;
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(kind.as_str(), "step" | "overview") => {
                self.tabs.message(
                    &mut self.stdout,
                    &mut self.daemon,
                    kind.as_str(),
                    &target,
                    &props,
                )?;
            }
            Command::Upsert { kind, props, .. } if &*kind == "appearance" => {
                // What isn't there any more is as it is without a theme.
                let names = [
                    "scroll-bars",
                    "scroll-arrows",
                    "scroll-bar-side",
                    "group-look",
                    "second-language",
                    "second-language-for",
                    "switch-look",
                    "direction",
                    "tab-look",
                    "stepper-look",
                    "dial-look",
                    "differentiate-without-color",
                    "navigation-look",
                    "dialog-padding",
                    "button-order",
                    "dialog-buttons",
                    "buttons-padding",
                    "progress-block",
                    "item-size",
                    "list-padding",
                    "tool-size",
                    "tool-icon-size",
                    "toolbar-look",
                    "reduced-motion",
                ];
                let is_gone = |name: &&str| !props.iter().any(|p| p.key() == *name);
                let gone = names.into_iter().filter(is_gone).map(Prop::remove);
                let all: Vec<Prop> = props.iter().cloned().chain(gone).collect();
                self.on_appearance(&all)?;
            }
            Command::Patch { kind, props, .. } if &*kind == "appearance" => {
                self.on_appearance(&props)?;
            }
            Command::Destroy { id, .. } => {
                if !self.tabs.destroy(&mut self.stdout, &mut self.daemon, &id)?
                    && !self.bars.destroy(&mut self.stdout, &mut self.daemon, &id)?
                    && !self.selects.destroy(&mut self.stdout, &id)?
                    && !self.forms.destroy(&mut self.stdout, &id)?
                    && !self.smalls.destroy(&mut self.stdout, &id)?
                    && !self.rows.destroy(&id)
                    && !self.sources.destroy(&id)
                    && !self.sidebars.destroy(&mut self.stdout, &id)?
                    && !self.alerts.destroy(&id)
                {
                    self.handle_destroy(&id)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_expand(
        &mut self,
        seq: u64,
        targets: &[byo::ByteStr],
        props: &[Prop],
    ) -> io::Result<()> {
        let source_qid = match targets.first() {
            Some(t) => t.to_string(),
            None => return Ok(()),
        };

        // Extract the `kind` prop to determine control type
        let mut prop_map = props_to_map(props);
        self.name_after_row(&mut prop_map);
        if prop_map.get("kind").is_some_and(|k| Lists::is_ours(k)) {
            return self
                .lists
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| k == "select") {
            return self
                .selects
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| Forms::is_ours(k)) {
            return self
                .forms
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| Smalls::is_ours(k)) {
            return self
                .smalls
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| Sidebars::is_ours(k)) {
            return self
                .sidebars
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| Sources::is_ours(k)) {
            return self.sources.expand(
                &mut self.stdout,
                &mut self.daemon,
                seq,
                &source_qid,
                prop_map,
            );
        }
        if prop_map.get("kind").is_some_and(|k| Rows::is_ours(k)) {
            return self
                .rows
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| Alerts::is_ours(k)) {
            return self
                .alerts
                .expand(&mut self.stdout, seq, &source_qid, prop_map);
        }
        if prop_map.get("kind").is_some_and(|k| dialogs::is_ours(k)) {
            let look = self.alerts.look;
            return dialogs::expand(&mut self.stdout, (seq, &source_qid), &prop_map, look);
        }
        if prop_map.get("kind").is_some_and(|k| Tabs::is_ours(k)) {
            return self.tabs.expand(
                &mut self.stdout,
                &mut self.daemon,
                seq,
                &source_qid,
                prop_map,
            );
        }
        if prop_map.get("kind").is_some_and(|k| Bars::is_ours(k)) {
            return self.bars.expand(
                &mut self.stdout,
                &mut self.daemon,
                seq,
                &source_qid,
                prop_map,
            );
        }
        let control_kind = match prop_map.get("kind").map(|s| s.as_str()) {
            Some("button") => ControlKind::Button,
            Some("button-group") => ControlKind::ButtonGroup,
            Some("checkbox") => ControlKind::Checkbox,
            Some("slider") => ControlKind::Slider,
            Some("scrollbar") => ControlKind::Scrollbar,
            Some("scroll-view") => ControlKind::ScrollView,
            other => {
                tracing::warn!("unknown control kind: {other:?}");
                // The app is waiting for an answer, even if it's nothing.
                let mut em = Emitter::new(&mut self.stdout);
                return em.frame(|em| em.expanded_with(seq, |_| Ok(())));
            }
        };

        let mut around = None;
        if control_kind == ControlKind::Button
            && let Some(group) = prop_map.get("in").and_then(|id| self.daemon.get(id))
            && group.kind() == ControlKind::ButtonGroup
        {
            toolbar::put_into(&mut prop_map, group);
            let group = group.source_qid.clone();
            self.bars.join_group(&source_qid, &group);
            self.bars
                .put_spot(&self.daemon, &group, &source_qid, &mut prop_map);
            around = Some(group);
        }
        if control_kind == ControlKind::ButtonGroup {
            let is_navigation = self.bars.is_navigation(&self.daemon, &source_qid);
            toolbar::put_navigation(&mut prop_map, is_navigation);
        }
        if control_kind == ControlKind::ScrollView {
            let bars = (self.has_fixed_bars, self.has_left_bars);
            mark_bars(&mut prop_map, bars, self.arrows.as_deref());
        }
        let name = match control_kind {
            ControlKind::Button => "button",
            ControlKind::ButtonGroup => "button-group",
            _ => "",
        };
        if !name.is_empty()
            && let Some(place) = self.bars.join(&source_qid, name, &prop_map)
        {
            toolbar::put_at(&mut prop_map, place);
            if self.bars.is_solid(&source_qid) {
                prop_map.insert(toolbar::SOLID.to_owned(), String::new());
            }
        }

        // Update existing state or create new.
        // For re-expansions, preserve interaction state (hover, pressed, etc.)
        // and internal state (scroll positions, content/viewport sizes).
        if let Some(existing) = self.daemon.get_mut(&source_qid)
            && existing.kind() == control_kind
        {
            existing.update_props(&prop_map);
        } else {
            self.daemon.remove(&source_qid);
            let state = ControlState::new(control_kind, &source_qid, &prop_map);
            self.daemon.register(state);
        }
        let is_alone = self.daemon.scrollbar_parent(&source_qid).is_none();
        if let Some(state) = self.daemon.get_mut(&source_qid) {
            // Otherwise, its scroll-view says so.
            if is_alone && control_kind == ControlKind::Scrollbar {
                let bars = (self.has_fixed_bars, self.has_left_bars);
                mark_bars(&mut state.props, bars, self.arrows.as_deref());
            }
            state.is_native = native::is_widget(&self.native, state);
        }

        // Borrow daemon and stdout separately for the closure
        let daemon = &self.daemon;
        let state = daemon.get(&source_qid).unwrap();

        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| em.expanded_with(seq, |em| draw_control(em, state)))?;

        debug!("expanded {control_kind:?} {source_qid}");
        if let Some(group) = around {
            self.bars
                .settle_group(&mut self.stdout, &mut self.daemon, &group)?;
        }
        self.bars
            .arrange_around(&mut self.stdout, &mut self.daemon, &source_qid)
    }

    /// What has no label of its own is called like the row that it is in, for screen readers.
    fn name_after_row(&self, props: &mut HashMap<String, String>) {
        let has_name = |name: &str| props.get(name).is_some_and(|v| !v.is_empty());
        if has_name("label") || has_name("aria-label") {
            return;
        }
        let row = props.get("in").and_then(|id| self.rows.label_of(id));
        if let Some(label) = row.map(str::to_owned) {
            props.insert("aria-label".to_owned(), label);
        }
    }

    /// Someone has clicked on the label of a row. That changes what is in it, if there is only one thing
    /// that this can mean.
    /// The checkboxes that are directly in a row
    fn boxes_in(&self, row: &str) -> Vec<String> {
        let is_inside = |s: &&ControlState| {
            s.kind() == ControlKind::Checkbox && s.props.get("in").is_some_and(|id| id == row)
        };
        let boxes = self.daemon.controls.values().filter(is_inside);
        boxes.map(|s| s.source_qid.clone()).collect()
    }

    fn has_switch(&self, row: &str) -> bool {
        !self.forms.switches_in(row).is_empty() || !self.boxes_in(row).is_empty()
    }

    fn on_row_label(&mut self, name: &str, seq: u64, row: &str, props: &[Prop]) -> io::Result<()> {
        let switches = self.forms.switches_in(row);
        let boxes = self.boxes_in(row);
        let handled = match (&switches[..], &boxes[..]) {
            ([id], []) => {
                let owner = (id.clone(), "root".to_owned());
                self.forms
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?
            }
            ([], [id]) => return self.on_click(name, seq, id, props),
            _ => false,
        };
        self.answer(name, seq, handled.into())
    }

    fn handle_event(
        &mut self,
        kind: &EventKind,
        seq: u64,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        debug!("received event {}({seq}) target={id}", kind.as_str());

        if let Some(owner) = self.alerts.owner_of(id) {
            let name = kind.as_str();
            let handled =
                self.alerts
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            let handled = handled.to_string();
            return Emitter::new(&mut self.stdout)
                .frame(|em| byo_write!(em, !ack {name} {seq} handled={handled}));
        }

        if let Some(owner) = self.tabs.owner_of(id) {
            let name = kind.as_str();
            let answer =
                self.tabs
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            return self.answer(name, seq, answer);
        }

        if Sidebars::is_setting(id) {
            let handled = self.sidebars.on_setting(&mut self.stdout, id, props)?;
            return self.answer(kind.as_str(), seq, handled.into());
        }

        if let Some(owner) = self.sidebars.owner_of(id) {
            let name = kind.as_str();
            if name == "navigate" && owner.1 == "root" {
                let is_asked = self.sidebars.navigate(
                    &mut self.stdout,
                    &mut self.daemon,
                    seq,
                    &owner.0,
                    props,
                )?;
                return match is_asked {
                    true => Ok(()),
                    false => self.answer(name, seq, false.into()),
                };
            }
            if self.on_tab(name, &owner, props)? {
                return self.answer(name, seq, true.into());
            }
            let answer =
                self.sidebars
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            if self.sidebars.take_left() {
                self.fold_fields(&owner.0, props)?;
            }
            return self.answer(name, seq, answer);
        }

        if let Some(owner) = self.sources.owner_of(id) {
            let name = kind.as_str();
            let answer =
                self.sources
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            return self.answer(name, seq, answer);
        }

        let owner = self.rows.owner_of(id);
        if let Some(owner) = owner.filter(|_| *kind != EventKind::Fire) {
            let target = props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == "target" => Some(&**value),
                _ => None,
            });
            let pressed = target.and_then(|t| self.rows.pressed_row(t));
            // A click on the label may change a switch.
            let pressed = pressed.filter(|(row, is_grip)| *is_grip || !self.has_switch(row));
            let row = pressed.as_ref().map(|(row, _)| row.as_str());
            let name = kind.as_str();
            let answer =
                self.rows
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props, row)?;
            return self.answer(name, seq, answer);
        }

        // Before the other controls, as the ID of a row can begin like that of what is in it.
        if let Some(row) = self.rows.row_of(id).map(str::to_owned) {
            return self.on_row_label(kind.as_str(), seq, &row, props);
        }

        // Buttons in the expansion of a control of ours tell us that they are pressed.
        // Another control can have an ID that begins like that of a part of one.
        let is_control = self.daemon.resolve(id).is_some() || self.lists.owner_of(id).is_some();
        // So the one that has most of the ID gets it, such as the select `fruit-menu` instead of the toolbar item `fruit`.
        let (form, bar) = (self.forms.owner_of(id), self.bars.owner_of(id));
        let (select, small) = (self.selects.owner_of(id), self.smalls.owner_of(id));
        let rests = [&form, &bar, &select, &small].into_iter().flatten();
        let least = rests.map(|(_, part)| part.len()).min();
        let is_it = |owner: &(String, String)| !is_control && Some(owner.1.len()) == least;
        if let Some(owner) = form.filter(is_it) {
            let name = kind.as_str();
            let handled =
                self.forms
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            // A stepper has to know when it is released.
            let captures = handled && name == "pointerdown" && matches!(&*owner.1, "less" | "more");
            let handled = handled.to_string();
            return Emitter::new(&mut self.stdout).frame(|em| {
                byo_write!(em, !ack {name} {seq} handled={handled}
                    if captures { capture="true" })
            });
        }

        if let Some(owner) = small.filter(is_it) {
            let name = kind.as_str();
            let answer =
                self.smalls
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            return self.answer(name, seq, answer);
        }

        if let Some(owner) = bar.filter(is_it) {
            let name = kind.as_str();
            let view = self.bars.page_behind_bar(&owner.0);
            if let Some(view) = view.filter(|_| name == "back" && owner.1 == "root") {
                let owner = (view, "back".to_owned());
                let (out, daemon) = (&mut self.stdout, &mut self.daemon);
                let answer = self
                    .sidebars
                    .on_event(out, daemon, "press", &owner, props)?;
                return self.answer(name, seq, answer);
            }
            let answer =
                self.bars
                    .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?;
            return self.answer(name, seq, answer);
        }

        // Timer fire events use a naming convention: {scrollbar_prefix}-fade
        if *kind == EventKind::Fire {
            return self.on_fire(seq, id);
        }

        let name = kind.as_str();
        if let Some(handled) = self.lists.on_header(&mut self.stdout, name, id, props)? {
            let captures = handled && name == "pointerdown";
            let handled = handled.to_string();
            return Emitter::new(&mut self.stdout).frame(|em| {
                byo_write!(em, !ack {name} {seq} handled={handled}
                    if captures { capture="true" })
            });
        }

        if let Some(answer) = self.lists.on_letters(&mut self.stdout, name, id, props)? {
            return self.answer(name, seq, answer);
        }

        if let Some(answer) = self.lists.on_swipe(&mut self.stdout, name, id, props)? {
            return self.answer(name, seq, answer);
        }

        if let Some(owner) = self.lists.owner_of(id) {
            let handled = self.lists.on_event(&mut self.stdout, name, &owner, props)?;
            let mut em = Emitter::new(&mut self.stdout);
            if handled && name == "pointerdown" && self.lists.is_pressed(&owner) {
                return em
                    .frame(|em| byo_write!(em, !ack {name} {seq} handled="true" capture="true"));
            }
            let handled = handled.to_string();
            return em.frame(|em| byo_write!(em, !ack {name} {seq} handled={handled}));
        }

        if let Some(owner) = select.filter(is_it) {
            let name = kind.as_str();
            let handled = self
                .selects
                .on_event(&mut self.stdout, &mut self.daemon, name, &owner, props)?
                .to_string();
            let mut em = Emitter::new(&mut self.stdout);
            return em.frame(|em| byo_write!(em, !ack {name} {seq} handled={handled}));
        }

        // Look up which control this expansion ID belongs to
        let source_qid = match self.daemon.resolve(id) {
            Some(qid) => qid.to_owned(),
            None => {
                debug!("  unknown ID {id}, ACK-only");
                // Unknown ID — ACK and move on
                let ack_kind = kind.as_str();
                let mut em = Emitter::new(&mut self.stdout);
                return em.frame(|em| byo_write!(em, !ack {ack_kind} {seq} handled=true));
            }
        };

        // Emit ACK + response in a single APC frame to reduce pipe traffic.
        // Each handler writes ACK + visual patches + forwarded events together.
        let ack_kind = kind.as_str();

        let expansion_id = id.to_owned();

        if *kind == EventKind::Scroll
            && let Some(list) = self.lists.owner_of(&source_qid)
            && self.lists.on_swipe_scroll(&mut self.stdout, &list, props)?
        {
            return self.answer(ack_kind, seq, true.into());
        }

        if *kind == EventKind::Resize && id.ends_with("-root") {
            self.bars
                .measure(&mut self.stdout, &mut self.daemon, &source_qid, props)?;
        }

        let is_native = self.daemon.get(&source_qid).is_some_and(|s| s.is_native);
        match kind {
            _ if is_native && ack_kind == "no-icon" => {
                let size = Some(native::size_of_missing(props));
                let state = self.daemon.get_mut(&source_qid).expect("it is there");
                let is_new = state.drawn_icon != size;
                state.drawn_icon = size;
                let state = &*state;
                Emitter::new(&mut self.stdout).frame(|em| {
                    byo_write!(em, !ack {ack_kind} {seq} handled=true)?;
                    if is_new {
                        native::draw(em, state)
                    } else {
                        Ok(())
                    }
                })?;
            }
            EventKind::Press | EventKind::Change | EventKind::Input if is_native => {
                self.on_widget(kind, seq, &source_qid, props)?;
            }
            EventKind::PointerEnter => {
                self.on_pointer_enter(ack_kind, seq, &source_qid, &expansion_id)?;
            }
            EventKind::PointerLeave => {
                self.on_pointer_leave(ack_kind, seq, &source_qid, &expansion_id)?;
            }
            // Only the primary button works controls. What the others do is up to
            // whatever the control is in.
            EventKind::PointerDown | EventKind::PointerUp
                if !is_primary_button(props) && !self.is_jump(kind, id, props) =>
            {
                let mut em = Emitter::new(&mut self.stdout);
                em.frame(|em| byo_write!(em, !ack {ack_kind} {seq} handled=false))?;
            }
            EventKind::PointerDown => {
                self.on_pointer_down(ack_kind, seq, &source_qid, props, &expansion_id)?;
            }
            // The capture can end without a release.
            EventKind::PointerUp | EventKind::LostPointerCapture => {
                self.on_pointer_up(ack_kind, seq, &source_qid)?;
            }
            EventKind::PointerMove => {
                self.on_pointer_move(ack_kind, seq, &source_qid, props, &expansion_id)?;
            }
            EventKind::Click => {
                self.on_click(ack_kind, seq, &source_qid, props)?;
            }
            EventKind::KeyDown => self.on_key_down(seq, &source_qid, props)?,
            EventKind::KeyUp => self.on_key_up(seq, &source_qid, props)?,
            EventKind::Focus | EventKind::Blur => {
                let is_directed = props.iter().any(|p| p.key() == "directional");
                self.on_focus(ack_kind, seq, &source_qid, is_directed)?;
            }
            EventKind::Scroll => {
                self.on_scroll(ack_kind, seq, &source_qid, props)?;
                self.on_list_moved(&source_qid, props, true)?;
            }
            EventKind::Resize => {
                self.on_resize(ack_kind, seq, &source_qid, props)?;
                self.on_list_moved(&source_qid, props, false)?;
            }
            _ => {
                let mut em = Emitter::new(&mut self.stdout);
                em.frame(|em| byo_write!(em, !ack {ack_kind} {seq} handled=true))?;
            }
        }

        Ok(())
    }

    /// A tab at the bottom of a phone was pressed. That is the same as choosing its entry in the sidebar.
    fn on_tab(&mut self, name: &str, owner: &(String, String), props: &[Prop]) -> io::Result<bool> {
        let Some((list, target)) = self.sidebars.tab_of(name, owner, props) else {
            return Ok(false);
        };
        let list = list.to_owned();
        self.fold_fields(&owner.0, props)?;
        match target {
            Target::Entry(index) => {
                self.sources
                    .choose_for(&mut self.stdout, &mut self.daemon, &list, index, props)?;
            }
            Target::More => {
                self.sidebars
                    .show_more(&mut self.stdout, &mut self.daemon, &owner.0, props)?;
            }
        }
        Ok(true)
    }

    /// It is another page now, also if someone was just searching in the one before.
    fn fold_fields(&mut self, view: &str, props: &[Prop]) -> io::Result<()> {
        let app = view.split_once(':').map_or("", |(app, _)| app);
        self.bars
            .fold_all(&mut self.stdout, &mut self.daemon, app, props)
    }

    /// What is only there on a phone or in narrow windows, after anything may have changed
    fn update_phone(&mut self) -> io::Result<()> {
        let has_phone = self.sidebars.has_phone();
        self.menus.follow(&mut self.stdout, has_phone)?;
        let starts = self
            .sidebars
            .update_tabs(&mut self.stdout, &mut self.sources, &self.menus)?;
        for (list, index) in starts {
            self.sources
                .choose_for(&mut self.stdout, &mut self.daemon, &list, index, &[])?;
        }
        let (heads, paged) = (self.sidebars.heads(), self.sidebars.paged());
        self.bars
            .set_heads(&mut self.stdout, &mut self.daemon, heads, paged)
    }

    fn answer(&mut self, name: &str, seq: u64, answer: Answer) -> io::Result<()> {
        let handled = answer.handled.to_string();
        Emitter::new(&mut self.stdout).frame(|em| {
            byo_write!(em, !ack {name} {seq} handled={handled}
                if answer.captures { capture="true" }
                if let Some(action) = answer.action { action={action} })
        })
    }

    /// Whether someone wants a scroll bar to go where they press it with the button in the middle.
    fn is_jump(&self, kind: &EventKind, id: &str, props: &[Prop]) -> bool {
        byo_read_props!(props, button: i64 = "button" | 0);
        let bar = self.daemon.resolve(id).and_then(|bar| self.daemon.get(bar));
        *kind == EventKind::PointerDown
            && button == 1
            && id.ends_with("-track")
            && bar.is_some_and(|b| {
                b.kind() == ControlKind::Scrollbar && b.scrollbar_style() == "classic"
            })
    }

    /// If a scroll-view is that of a list, it shows other items now.
    fn on_list_moved(&mut self, id: &str, props: &[Prop], is_scroll: bool) -> io::Result<()> {
        if !is_scroll {
            byo_read_props!(props, width: f64 = "width");
            self.sources.resized(id, width);
        }
        let Some(owner) = self.lists.owner_of(id) else {
            return Ok(());
        };
        byo_read_props!(props,
            scroll_y: f64 = "scroll-y",
            width: f64 = "width",
            height: f64 = "height",
        );
        let (size, scroll) = match is_scroll {
            true => (None, Some(scroll_y)),
            false => (Some((width, height)), None),
        };
        let is_turned = mirror::is_turned(props);
        self.lists
            .moved(&mut self.stdout, &owner, id, size, scroll, is_turned)
    }

    /// The theme can want scroll bars that are always there, buttons at their ends, and other switches
    /// and groups of settings.
    fn on_appearance(&mut self, props: &[Prop]) -> io::Result<()> {
        for prop in props {
            let is = |wanted: &str| matches!(prop, Prop::Value { value, .. } if &**value == wanted);
            match prop.key() {
                "direction" => {
                    let is_vertical = is("vertical");
                    self.lists.set_vertical(&mut self.stdout, is_vertical)?;
                    self.sources.set_vertical(is_vertical);
                    self.alerts.set_vertical(is_vertical);
                    if mirror::set_vertical(is_vertical) {
                        self.bars.turned(&mut self.stdout)?;
                    }
                }
                "second-language" | "second-language-for" => {
                    let value = match prop {
                        Prop::Value { value, .. } => value.to_string(),
                        _ => String::new(),
                    };
                    match prop.key() {
                        "second-language" => self.second.0 = value,
                        _ => self.second.1 = value,
                    }
                    if second::set(&self.second.0, &self.second.1) {
                        self.rows.show_second(&mut self.stdout)?;
                        self.sources.show_second(&mut self.stdout)?;
                        let all = self.daemon.controls.values();
                        let mut all = all.filter(|s| matches!(s.kind(), ControlKind::Button));
                        Emitter::new(&mut self.stdout)
                            .frame(|em| all.try_for_each(|s| patch_second(em, s)))?;
                    }
                }
                "group-look" => self.rows.set_etched(&mut self.stdout, is("etched"))?,
                "switch-look" => {
                    let look = match prop {
                        Prop::Value { value, .. } => forms::SwitchLook::parse(value),
                        _ => forms::SwitchLook::default(),
                    };
                    self.forms.set_switches(&mut self.stdout, look)?;
                }
                "tab-look" => {
                    self.forms
                        .set_look(&mut self.stdout, "tabs", is("folder"))?;
                    self.forms.set_wide_tabs(&mut self.stdout, is("wide"))?;
                    self.tabs.set_folders(&mut self.stdout, is("folder"))?;
                }
                "stepper-look" => {
                    self.forms
                        .set_look(&mut self.stdout, "stepper", is("stacked"))?;
                }
                "dial-look" => {
                    let looks = Looks {
                        has_ticks: is("ticks"),
                        ..self.smalls.looks()
                    };
                    self.smalls.set_looks(&mut self.stdout, looks)?;
                }
                "differentiate-without-color" => {
                    let looks = Looks {
                        has_shapes: !matches!(prop, Prop::Remove { .. }) && !is("false"),
                        ..self.smalls.looks()
                    };
                    self.smalls.set_looks(&mut self.stdout, looks)?;
                }
                "navigation-look" => {
                    if toolbar::set_round(is("round")) {
                        let all = self.daemon.controls.values();
                        let mut all = all.filter(|s| toolbar::can_be_round(s));
                        Emitter::new(&mut self.stdout).frame(|em| {
                            all.try_for_each(|s| match s.kind() {
                                ControlKind::ButtonGroup => toolbar::patch_group(em, s),
                                _ => toolbar::redraw_button(em, s),
                            })
                        })?;
                    }
                }
                // Dialogs that are there already stay as they are.
                "button-order" => self.alerts.look.confirms_first = is("confirm-first"),
                "dialog-buttons" => self.alerts.look.has_bar = is("bar"),
                "dialog-padding" => self.alerts.set_around(match prop {
                    Prop::Value { value, .. } => value.parse().ok(),
                    _ => None,
                }),
                "buttons-padding" => self.alerts.set_gap(match prop {
                    Prop::Value { value, .. } => value.parse().ok(),
                    _ => None,
                }),
                "progress-block" => {
                    let block = match prop {
                        Prop::Value { value, .. } => number(value),
                        _ => None,
                    };
                    self.forms.set_block(&mut self.stdout, block)?;
                }
                "tool-size" => {
                    let height = match prop {
                        Prop::Value { value, .. } => number(value),
                        _ => None,
                    };
                    if toolbar::set_height(height) {
                        let buttons = self.daemon.controls.values();
                        let mut buttons = buttons
                            .filter(|s| s.kind() == ControlKind::Button && toolbar::is_ours(s));
                        Emitter::new(&mut self.stdout)
                            .frame(|em| buttons.try_for_each(|s| toolbar::patch_icon(em, s)))?;
                        self.bars.restyle(&mut self.stdout, &mut self.daemon)?;
                    }
                }
                "tool-icon-size" => {
                    let size = match prop {
                        Prop::Value { value, .. } => number(value),
                        _ => None,
                    };
                    if toolbar::set_large_icons(size) {
                        self.bars.restyle(&mut self.stdout, &mut self.daemon)?;
                    }
                }
                "toolbar-look" => {
                    if toolbar::set_captions(is("labels")) {
                        self.bars.restyle(&mut self.stdout, &mut self.daemon)?;
                    }
                }
                "item-size" => {
                    let line = match prop {
                        Prop::Value { value, .. } => number(value),
                        _ => None,
                    };
                    self.lists.set_line(&mut self.stdout, line)?;
                }
                "list-padding" => {
                    let space = match prop {
                        Prop::Value { value, .. } => number(value),
                        _ => None,
                    };
                    self.lists.set_space(&mut self.stdout, space)?;
                }
                "reduced-motion" => {
                    let is_still = !matches!(prop, Prop::Remove { .. }) && !is("false");
                    self.sidebars.set_still(&mut self.stdout, is_still)?;
                    let looks = Looks {
                        is_calm: is_still,
                        ..self.smalls.looks()
                    };
                    self.smalls.set_looks(&mut self.stdout, looks)?;
                }
                "scroll-bars" => {
                    self.has_fixed_bars =
                        matches!(prop, Prop::Value { value, .. } if &**value == "always");
                }
                "scroll-bar-side" => {
                    self.has_left_bars =
                        matches!(prop, Prop::Value { value, .. } if &**value == "left");
                }
                "scroll-arrows" => {
                    self.arrows = match prop {
                        Prop::Remove { .. } | Prop::Refer { .. } => None,
                        _ if is("false") => None,
                        _ if is(expand::TOGETHER) => Some(expand::TOGETHER.to_owned()),
                        _ if is(expand::ON_KNOB) => Some(expand::ON_KNOB.to_owned()),
                        _ => Some("ends".to_owned()),
                    };
                }
                _ => {}
            }
        }
        let bars = (self.has_fixed_bars, self.has_left_bars);
        let arrows = self.arrows.as_deref();
        let views = self.daemon.controls.values_mut();
        let views = views.filter(|s| s.kind() == ControlKind::ScrollView);
        let changed: Vec<&ControlState> = views
            .filter_map(|state| mark_bars(&mut state.props, bars, arrows).then_some(&*state))
            .collect();
        if !changed.is_empty() {
            Emitter::new(&mut self.stdout)
                .frame(|em| changed.iter().try_for_each(|s| emit_visual_patch(em, s)))?;
        }
        self.mark_single_bars()
    }

    /// Scrollbars that are in no scroll-view follow the theme, too. They have other parts then.
    fn mark_single_bars(&mut self) -> io::Result<()> {
        let bars = (self.has_fixed_bars, self.has_left_bars);
        let arrows = self.arrows.as_deref();
        let all = self.daemon.controls.values();
        let single = all.filter(|s| s.kind() == ControlKind::Scrollbar);
        let single = single.filter(|s| self.daemon.scrollbar_parent(&s.source_qid).is_none());
        let single: Vec<String> = single.map(|s| s.source_qid.clone()).collect();
        for id in single {
            let Some(state) = self.daemon.get_mut(&id) else {
                continue;
            };
            let (was_classic, was_native) = (state.scrollbar_style() == "classic", state.is_native);
            let old = match (expand::has_arrows(state), expand::is_on_knob(state)) {
                (_, true) => &["start", "way", "end"][..],
                (true, _) => &["less", "more"],
                _ => &[],
            };
            if !mark_bars(&mut state.props, bars, arrows) {
                continue;
            }
            state.is_native = native::is_widget(&self.native, state);
            let is_classic = state.scrollbar_style() == "classic";
            if !is_classic && !was_classic {
                Emitter::new(&mut self.stdout).frame(|em| emit_visual_patch(em, state))?;
                continue;
            }
            Emitter::new(&mut self.stdout).frame(|em| {
                // Its root has to stay, as that is what is shown where the scrollbar is.
                if !was_native && !state.is_native {
                    let grip = was_classic.then_some("grip");
                    for part in old.iter().copied().chain(grip) {
                        em.destroy("view", &format!("{}-{part}", state.id_prefix))?;
                    }
                }
                draw_control(em, state)
            })?;
        }
        Ok(())
    }

    fn on_fire(&mut self, seq: u64, id: &str) -> io::Result<()> {
        if let Some(prefix) = id.strip_suffix("-again") {
            let bar = self.daemon.resolve(&format!("{prefix}-track"));
            let bar = bar.map(str::to_owned);
            ack_only(&mut self.stdout, "fire", seq)?;
            return bar.map_or(Ok(()), |bar| self.scroll_while_held(&bar, AGAIN));
        }
        if let Some(prefix) = id.strip_suffix("-settle") {
            let slider = self.daemon.resolve(&format!("{prefix}-root"));
            let slider = slider.map(str::to_owned);
            ack_only(&mut self.stdout, "fire", seq)?;
            return slider.map_or(Ok(()), |slider| self.settle_slider(&slider));
        }
        if let Some(prefix) = id.strip_suffix("-dropped") {
            ack_only(&mut self.stdout, "fire", seq)?;
            return self
                .rows
                .on_dropped(&mut self.stdout, &mut self.daemon, prefix);
        }
        if let Some(prefix) = id.strip_suffix("-pulled") {
            ack_only(&mut self.stdout, "fire", seq)?;
            return self.on_pulled(prefix);
        }
        if let Some(prefix) = id.strip_suffix("-swiped") {
            ack_only(&mut self.stdout, "fire", seq)?;
            return self.lists.on_swiped(&mut self.stdout, prefix);
        }
        if let Some(prefix) = id.strip_suffix("-late") {
            ack_only(&mut self.stdout, "fire", seq)?;
            return self.lists.on_late(&mut self.stdout, prefix);
        }
        if let Some(prefix) = id.strip_suffix("-bars") {
            let view = self.daemon.resolve(&format!("{prefix}-viewport"));
            let view = view.map(str::to_owned);
            ack_only(&mut self.stdout, "fire", seq)?;
            return view.map_or(Ok(()), |view| self.settle_bars(&view));
        }
        // Timer IDs follow the convention: {scrollbar_prefix}-fade
        let scrollbar_prefix = match id.strip_suffix("-fade") {
            Some(s) => s,
            None => {
                debug!("  fire: unknown timer {id}, ACK-only");
                let mut em = Emitter::new(&mut self.stdout);
                return em.frame(|em| byo_write!(em, !ack fire {seq} handled=true));
            }
        };

        // Find the scrollbar by ID prefix
        let source_qid = self
            .daemon
            .controls
            .iter()
            .find(|(_, state)| {
                matches!(state.kind_state, KindState::Scrollbar { .. })
                    && state.id_prefix == scrollbar_prefix
            })
            .map(|(qid, _)| qid.clone());

        let source_qid = match source_qid {
            Some(qid) => qid,
            None => {
                debug!("  fire: no scrollbar for timer {id}");
                let mut em = Emitter::new(&mut self.stdout);
                return em.frame(|em| byo_write!(em, !ack fire {seq} handled=true));
            }
        };

        let state = self.daemon.get_mut(&source_qid).unwrap();

        // If the scrollbar is currently hovered, re-arm the timer instead of hiding
        if state.is_scrollbar_active() {
            let timer_id = id;
            let mut em = Emitter::new(&mut self.stdout);
            return em.frame(|em| {
                byo_write!(em, !ack fire {seq} handled=true)?;
                byo_write!(em, +timer {timer_id} delay=2000)
            });
        }

        // Fade out: set invisible and patch
        if let KindState::Scrollbar { fade_visible, .. } = &mut state.kind_state {
            *fade_visible = false;
        }

        let daemon = &self.daemon;
        let state = daemon.get(&source_qid).unwrap();
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack fire {seq} handled=true)?;
            emit_visual_patch(em, state)
        })
    }

    fn handle_destroy(&mut self, id: &str) -> io::Result<()> {
        // The orchestrator sends `-type {qualified_id}` for the control as well as
        // the objects of its expansion. Only the former matters: parts also go
        // away when a control is expanded differently.
        if self.lists.destroy(&mut self.stdout, id)? {
            return Ok(());
        }
        if self.daemon.get(id).is_some() {
            debug!("destroy control {id}");
            self.pulls.forget(id);
            self.daemon.remove(id);
        }
        Ok(())
    }
}

/// Draw all of a control: for its expansion, or if it is made in another way now.
fn draw_control<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    match state.kind() {
        ControlKind::ButtonGroup if state.is_native => native_bars::expand_group(em, state),
        _ if state.is_native => native::draw(em, state),
        ControlKind::Button if toolbar::is_ours(state) => toolbar::expand_button(em, state),
        ControlKind::Button => expand_button(em, state),
        ControlKind::ButtonGroup => toolbar::expand_group(em, state),
        ControlKind::Checkbox => expand_checkbox(em, state),
        ControlKind::Slider => expand_slider(em, state),
        ControlKind::Scrollbar => expand_scrollbar(em, state),
        ControlKind::ScrollView => expand_scroll_view(em, state),
    }
}

/// Emit a visual patch for the current state of a control.
fn emit_visual_patch<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    match state.kind() {
        _ if state.is_native => native::draw(em, state),
        ControlKind::Button if toolbar::is_ours(state) => toolbar::patch_button(em, state),
        ControlKind::Button => patch_button_state(em, state),
        ControlKind::ButtonGroup => toolbar::patch_group(em, state),
        ControlKind::Checkbox => patch_checkbox_state(em, state),
        ControlKind::Slider => patch_slider_state(em, state),
        ControlKind::Scrollbar => patch_scrollbar_state(em, state),
        ControlKind::ScrollView => patch_scroll_view_state(em, state),
    }
}

/// Emit an ACK-only frame (no additional response).
fn ack_only(stdout: &mut dyn Write, kind: &str, seq: u64) -> io::Result<()> {
    let mut em = Emitter::new(stdout);
    em.frame(|em| byo_write!(em, !ack {kind} {seq} handled=true))
}

/// Read an f64 from a prop map, returning a default if missing or unparseable.
fn get_f64(map: &HashMap<String, String>, key: &str, default: f64) -> f64 {
    map.get(key).and_then(|v| number(v)).unwrap_or(default)
}

/// Convert a Prop slice to a HashMap for easy lookup.
fn props_to_map(props: &[Prop]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for prop in props {
        match prop {
            Prop::Value { key, value } => {
                map.insert(key.to_string(), value.to_string());
            }
            Prop::Boolean { key } => {
                map.insert(key.to_string(), String::new());
            }
            Prop::Remove { .. } | Prop::Refer { .. } => {}
        }
    }
    map
}

/// Until the input ends
pub fn run(mut io: Io, args: Vec<String>) -> i32 {
    info!("controls daemon starting");
    byo_kit::formats::begin();
    let output = Gathered::default();

    // Claim button, checkbox, slider
    {
        let mut em = Emitter::new(output.clone());
        em.frame(|em| {
            byo_write!(em,
                #claim button, button-group, checkbox, slider, scrollbar, scroll-view
                #claim list-view, grid-view, list-item, select
                #claim switch, radio-group, segmented, tabs, stepper, progress-bar, share-bar
                #claim source-list, source-item
                #claim navigation-view, toolbar, toolbar-item, toolbar-space, toolbar-separator
                #claim tab-view, tab, alert, dialog, form-group, form-row
                #claim dial, spinner, status-light, help-button, hyperlink
                #observe appearance, screen, native-widgets, region
                #handle tab-view?step, tab-view?overview
                #handle toolbar?customize, navigation-view?toggle
                #handle source-list?select, source-list?reveal, source-list?focus
                #handle scroll-view?scroll-to, scroll-view?scroll-by
                #handle scrollbar?scrolled
                #handle list-view?select, list-view?reveal, list-view?focus
                #handle grid-view?select, grid-view?reveal, grid-view?focus
            )
        })
        .and_then(|()| output.send(&mut io.output))
        .expect("failed to claim types");
    }

    // Main event loop
    let mut handler = StdinHandler::new(output.clone());
    // On its own, an app has an address in some places.
    if cfg!(debug_assertions) || args.iter().any(|a| a == "--alone") {
        handler.sidebars.warn();
    }
    let mut scanner = Scanner::new();
    let mut buf = [0u8; 8192];

    loop {
        let n = match io.input.read(&mut buf) {
            Ok(0) => break, // EOF
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("stdin read error: {e}");
                break;
            }
        };
        scanner.feed(&buf[..n], &mut handler);
        if let Err(e) = output.send(&mut io.output) {
            tracing::warn!("can't write: {e}");
        }
    }

    info!("controls daemon exiting");
    0
}

#[cfg(test)]
mod tests;
