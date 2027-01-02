//! What pointers do to buttons, checkboxes, sliders and scroll bars.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo::{byo_read_props, byo_write};
use tracing::debug;

use byo_kit::mirror;

use crate::expand::resolve_scrollbar_style;
use crate::scrolling::{FIRST_AGAIN, ScrollbarTarget, emit_scroll_to};
use crate::state::{ControlKind, KindState};
use crate::{StdinHandler, ack_only, emit_visual_patch, expand, get_f64, toolbar};

/// Whether a press or release is of the left mouse button, or a finger.
pub fn is_primary_button(props: &[Prop]) -> bool {
    byo_read_props!(props, button: i64 = "button" | 0);
    button == 0
}

impl StdinHandler {
    pub fn on_pointer_enter(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        expansion_id: &str,
    ) -> io::Result<()> {
        let state = match self.daemon.get_mut(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        if state.disabled {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        // Scrollbar sub-element hover tracking
        let mut fade_cancel_timer: Option<String> = None;
        match &mut state.kind_state {
            KindState::Scrollbar {
                thumb_hover,
                track_hover,
                fade_visible,
                ..
            } => {
                match Self::scrollbar_target_kind(&state.id_prefix, expansion_id) {
                    ScrollbarTarget::Thumb => *thumb_hover = true,
                    ScrollbarTarget::Track => *track_hover = true,
                    ScrollbarTarget::Arrow(_)
                    | ScrollbarTarget::End(_)
                    | ScrollbarTarget::Other => {}
                }
                // Fade-in on hover and cancel any pending fade-out timer
                if resolve_scrollbar_style(&state.props) == "modern" {
                    *fade_visible = true;
                    fade_cancel_timer = Some(format!("{}-fade", state.id_prefix));
                }
            }
            KindState::Button { hover, .. }
            | KindState::Checkbox { hover, .. }
            | KindState::Slider { hover, .. } => {
                *hover = true;
            }
            _ => {}
        }

        let wants_enter = state.app_wants_event(&EventKind::PointerEnter);
        let enter_seq = if wants_enter {
            Some(self.daemon.next_seq("pointerenter"))
        } else {
            None
        };

        let daemon = &self.daemon;
        let state = daemon.get(source_qid).unwrap();
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
            emit_visual_patch(em, state)?;
            if let Some(ref timer_id) = fade_cancel_timer {
                byo_write!(em, -timer {timer_id.as_str()})?;
            }
            if let Some(seq) = enter_seq {
                byo_write!(em, !pointerenter {seq} {source_qid})?;
            }
            Ok(())
        })
    }

    pub fn on_pointer_leave(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        expansion_id: &str,
    ) -> io::Result<()> {
        let state = match self.daemon.get_mut(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        if state.disabled {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        let mut fade_arm_timer: Option<String> = None;
        match &mut state.kind_state {
            KindState::Scrollbar {
                thumb_hover,
                track_hover,
                ..
            } => {
                match Self::scrollbar_target_kind(&state.id_prefix, expansion_id) {
                    ScrollbarTarget::Thumb => {
                        *thumb_hover = false;
                        // Don't clear thumb_pressed here — it's cleared on PointerUp.
                        // With pointer capture, PointerLeave fires when the cursor
                        // exits the thumb bounds but drag should continue.
                    }
                    ScrollbarTarget::Track => *track_hover = false,
                    ScrollbarTarget::Arrow(_)
                    | ScrollbarTarget::End(_)
                    | ScrollbarTarget::Other => {}
                }
                // Arm fade-out timer on leave (fade_visible stays true until timer fires)
                if resolve_scrollbar_style(&state.props) == "modern" {
                    fade_arm_timer = Some(format!("{}-fade", state.id_prefix));
                }
            }
            KindState::Button { hover, pressed } | KindState::Checkbox { hover, pressed, .. } => {
                *hover = false;
                *pressed = false;
            }
            // It has the pointer captured, so it is dragged outside too.
            KindState::Slider { hover, .. } => *hover = false,
            _ => {}
        }

        let wants_leave = state.app_wants_event(&EventKind::PointerLeave);
        let leave_seq = if wants_leave {
            Some(self.daemon.next_seq("pointerleave"))
        } else {
            None
        };

        let daemon = &self.daemon;
        let state = daemon.get(source_qid).unwrap();
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
            emit_visual_patch(em, state)?;
            if let Some(ref timer_id) = fade_arm_timer {
                byo_write!(em, +timer {timer_id.as_str()} delay=2000)?;
            }
            if let Some(seq) = leave_seq {
                byo_write!(em, !pointerleave {seq} {source_qid})?;
            }
            Ok(())
        })
    }

    pub fn on_pointer_down(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        props: &[Prop],
        expansion_id: &str,
    ) -> io::Result<()> {
        let state = match self.daemon.get_mut(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        if state.disabled {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        if toolbar::opens_menu(state) {
            return self.press(ack_kind, ack_seq, source_qid, props);
        }

        let is_slider = state.kind() == ControlKind::Slider;
        let is_scrollbar = state.kind() == ControlKind::Scrollbar;

        if is_scrollbar {
            let target = Self::scrollbar_target_kind(&state.id_prefix, expansion_id);
            match target {
                ScrollbarTarget::Thumb => {
                    byo_read_props!(props,
                        height: f64 = "height" | 1.0,
                        width: f64 = "width" | 1.0,
                    );
                    let cx = mirror::across(props).unwrap_or(0.0);
                    let cy = mirror::down(props).unwrap_or(0.0);
                    let is_vertical = state.is_vertical();
                    let scroll_pos = get_f64(&state.props, "scroll-position", 0.0);
                    let thumb_pixels = if is_vertical { height } else { width };
                    let way = expand::knob_way(state).filter(|_| expand::is_on_knob(state));
                    let KindState::Scrollbar {
                        thumb_pressed,
                        drag_start_pos,
                        drag_start_cross,
                        drag_start_scroll,
                        drag_track_size,
                        content_size,
                        viewport_size,
                        ..
                    } = &mut state.kind_state
                    else {
                        unreachable!()
                    };
                    *thumb_pressed = true;
                    *drag_start_pos = if is_vertical { cy } else { cx };
                    *drag_start_cross = if is_vertical { cx } else { cy };
                    *drag_start_scroll = scroll_pos;
                    let thumb_pct = if *content_size > 0.0 {
                        (*viewport_size / *content_size).clamp(0.05, 1.0)
                    } else {
                        1.0
                    };
                    *drag_track_size = if let Some(way) = way {
                        // As if there was a thumb that can go as far as the knob
                        way / (1.0 - thumb_pct).max(0.01)
                    } else if thumb_pct > 0.0 {
                        thumb_pixels / thumb_pct
                    } else {
                        thumb_pixels
                    };

                    debug!(
                        "thumb_down: scrollbar={source_qid} content={:.0} viewport={:.0} \
                         thumb_px={thumb_pixels:.0} thumb_pct={thumb_pct:.3} track={:.0} \
                         scroll_pos={:.1} drag_start={:.1}",
                        *content_size,
                        *viewport_size,
                        *drag_track_size,
                        *drag_start_scroll,
                        *drag_start_pos,
                    );

                    let daemon = &self.daemon;
                    let state = daemon.get(source_qid).unwrap();
                    let mut em = Emitter::new(&mut self.stdout);
                    return em.frame(|em| {
                        byo_write!(em, !ack {ack_kind} {ack_seq} handled=true capture=true)?;
                        emit_visual_patch(em, state)
                    });
                }
                ScrollbarTarget::Track => {
                    byo_read_props!(props,
                        button: i64 = "button" | 0,
                        y: f64 = "y",
                        x: f64 = "x",
                        height: f64 = "height" | 1.0,
                        width: f64 = "width" | 1.0,
                    );
                    let is_vertical = state.is_vertical();
                    let pos = if is_vertical { y } else { x };
                    let track_size = if is_vertical { height } else { width };
                    let is_jump = button == 1 || props.iter().any(|p| p.key() == "mod-shift");
                    let is_classic = state.scrollbar_style() == "classic";
                    if is_classic
                        && !is_jump
                        && track_size > 0.0
                        && let KindState::Scrollbar { page_to, .. } = &mut state.kind_state
                    {
                        *page_to = Some(pos / track_size);
                        self.hold(ack_kind, ack_seq)?;
                        return self.scroll_while_held(source_qid, FIRST_AGAIN);
                    }

                    // Go where it was pressed.
                    let KindState::Scrollbar {
                        content_size,
                        viewport_size,
                        ..
                    } = &state.kind_state
                    else {
                        unreachable!()
                    };
                    let content_size = *content_size;
                    let viewport_size = *viewport_size;
                    let max_scroll = (content_size - viewport_size).max(0.0);

                    let new_scroll = if track_size > 0.0 {
                        (pos / track_size * max_scroll).min(max_scroll).max(0.0)
                    } else {
                        0.0
                    };

                    let parent = self.scroll_to(source_qid, new_scroll);
                    let state = self.daemon.get(source_qid).unwrap();
                    let mut em = Emitter::new(&mut self.stdout);
                    return em.frame(|em| {
                        byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                        emit_visual_patch(em, state)?;
                        emit_scroll_to(em, parent.as_deref(), is_vertical, new_scroll)
                    });
                }
                ScrollbarTarget::Arrow(is_more) => {
                    if let KindState::Scrollbar { arrow, .. } = &mut state.kind_state {
                        *arrow = Some(is_more);
                    }
                    self.hold(ack_kind, ack_seq)?;
                    return self.scroll_while_held(source_qid, FIRST_AGAIN);
                }
                ScrollbarTarget::End(is_end) => {
                    let KindState::Scrollbar {
                        content_size,
                        viewport_size,
                        ..
                    } = &state.kind_state
                    else {
                        unreachable!()
                    };
                    let most = (content_size - viewport_size).max(0.0);
                    let position = if is_end { most } else { 0.0 };
                    let is_vertical = state.is_vertical();
                    let parent = self.scroll_to(source_qid, position);
                    let state = self.daemon.get(source_qid).unwrap();
                    return Emitter::new(&mut self.stdout).frame(|em| {
                        byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                        emit_visual_patch(em, state)?;
                        emit_scroll_to(em, parent.as_deref(), is_vertical, position)
                    });
                }
                ScrollbarTarget::Other => {}
            }
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        match &mut state.kind_state {
            KindState::Button { pressed, .. } | KindState::Checkbox { pressed, .. } => {
                *pressed = true
            }
            KindState::Slider {
                pressed,
                drag_value,
                ..
            } => {
                *pressed = true;
                *drag_value = None;
            }
            _ => {}
        }
        if is_slider {
            self.handle_slider_pointer(ack_kind, ack_seq, props, source_qid, true)
        } else {
            let daemon = &self.daemon;
            let state = daemon.get(source_qid).unwrap();
            let mut em = Emitter::new(&mut self.stdout);
            em.frame(|em| {
                byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                emit_visual_patch(em, state)
            })
        }
    }

    pub fn on_pointer_up(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
    ) -> io::Result<()> {
        let state = match self.daemon.get_mut(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        if state.disabled {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        // Scrollbar thumb release
        if let KindState::Scrollbar {
            thumb_pressed,
            arrow,
            page_to,
            ..
        } = &mut state.kind_state
        {
            *thumb_pressed = false;
            let was_held = arrow.take().is_some() | page_to.take().is_some();
            let mut em = Emitter::new(&mut self.stdout);
            return em.frame(|em| {
                byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                if was_held {
                    em.destroy("timer", &format!("{}-again", state.id_prefix))?;
                }
                emit_visual_patch(em, state)
            });
        }

        let was_slider_pressed = state.pressed() && state.kind() == ControlKind::Slider;
        let value = state.slider_position();
        let wants_change = state.app_wants_event(&EventKind::Change);
        match &mut state.kind_state {
            KindState::Button { pressed, .. }
            | KindState::Checkbox { pressed, .. }
            | KindState::Slider { pressed, .. } => *pressed = false,
            _ => {}
        }
        let change_seq = if was_slider_pressed && wants_change {
            Some(self.daemon.next_seq("change"))
        } else {
            None
        };

        let daemon = &self.daemon;
        let state = daemon.get(source_qid).unwrap();
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
            emit_visual_patch(em, state)?;
            if let Some(seq) = change_seq {
                let v = value.unwrap_or(50.0);
                byo_write!(em, !change {seq} {source_qid} value={v.to_string()})?;
            }
            Ok(())
        })
    }

    pub fn on_pointer_move(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        props: &[Prop],
        expansion_id: &str,
    ) -> io::Result<()> {
        let state = match self.daemon.get(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };

        // Scrollbar thumb drag
        if matches!(
            state.kind_state,
            KindState::Scrollbar {
                thumb_pressed: true,
                ..
            }
        ) {
            return self.handle_scrollbar_thumb_drag(ack_kind, ack_seq, source_qid, props);
        }

        let _ = expansion_id; // used for scrollbar above
        if state.disabled || !state.pressed() || state.kind() != ControlKind::Slider {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }
        self.handle_slider_pointer(ack_kind, ack_seq, props, source_qid, false)
    }

    pub fn on_click(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let state = match self.daemon.get(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        // It did that when it was pressed. Keys only bring this, and don't say where.
        let was_pressed = toolbar::opens_menu(state) && props.iter().any(|p| p.key() == "client-x");
        if state.disabled || was_pressed {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }
        self.press(ack_kind, ack_seq, source_qid, props)
    }

    /// Someone has pressed a control that isn't disabled.
    pub fn press(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let state = match self.daemon.get(source_qid) {
            Some(s) => s,
            None => return ack_only(&mut self.stdout, ack_kind, ack_seq),
        };
        match state.kind() {
            ControlKind::Button if self.alerts.owner_of(source_qid).is_some() => {
                let owner = self.alerts.owner_of(source_qid).unwrap_or_default();
                self.alerts
                    .on_event(&mut self.stdout, &mut self.daemon, "press", &owner, props)?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            // It is in the expansion of another control.
            ControlKind::Button if self.forms.owner_of(source_qid).is_some() => {
                let owner = self.forms.owner_of(source_qid).unwrap_or_default();
                self.forms
                    .on_event(&mut self.stdout, &mut self.daemon, "press", &owner, props)?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            ControlKind::Button if self.sidebars.owner_of(source_qid).is_some() => {
                let owner = self.sidebars.owner_of(source_qid).unwrap_or_default();
                self.sidebars.on_event(
                    &mut self.stdout,
                    &mut self.daemon,
                    "press",
                    &owner,
                    props,
                )?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            ControlKind::Button if self.sources.owner_of(source_qid).is_some() => {
                let owner = self.sources.owner_of(source_qid).unwrap_or_default();
                self.sources.on_event(
                    &mut self.stdout,
                    &mut self.daemon,
                    "press",
                    &owner,
                    props,
                )?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            // It shows and hides a sidebar of the same app, which doesn't have to do anything for that.
            ControlKind::Button if state.props.contains_key("toggles") => {
                let side = state.props.get("toggles").map_or("", String::as_str);
                let app = source_qid.split_once(':').map_or("", |(app, _)| app);
                let side = format!("{app}:{side}");
                self.sidebars
                    .toggle(&mut self.stdout, &mut self.daemon, &side, props)?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            // The one that a `navigation-view` has in a toolbar
            ControlKind::Button if self.bars.page_behind(source_qid).is_some() => {
                let view = self.bars.page_behind(source_qid).unwrap_or_default();
                self.sidebars.on_event(
                    &mut self.stdout,
                    &mut self.daemon,
                    "press",
                    &(view, "back".to_owned()),
                    props,
                )?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            ControlKind::Button if self.bars.owner_of(source_qid).is_some() => {
                let owner = self.bars.owner_of(source_qid).unwrap_or_default();
                self.bars
                    .on_event(&mut self.stdout, &mut self.daemon, "press", &owner, props)?;
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
            ControlKind::Button => {
                let press_seq = if state.app_wants_event(&EventKind::Press) {
                    Some(self.daemon.next_seq("press"))
                } else {
                    None
                };
                let mut em = Emitter::new(&mut self.stdout);
                em.frame(|em| {
                    byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                    if let Some(seq) = press_seq {
                        // What it opens can come out of it.
                        let asked = byo_kit::opening::asked_by(props);
                        em.event("press", seq, source_qid, &asked)?;
                    }
                    Ok(())
                })?;
            }
            ControlKind::Checkbox => {
                self.handle_checkbox_click(ack_kind, ack_seq, source_qid)?;
                if let Some(owner) = self.alerts.owner_of(source_qid) {
                    self.alerts.on_event(
                        &mut self.stdout,
                        &mut self.daemon,
                        "press",
                        &owner,
                        props,
                    )?;
                }
            }
            ControlKind::ButtonGroup
            | ControlKind::Slider
            | ControlKind::Scrollbar
            | ControlKind::ScrollView => {
                ack_only(&mut self.stdout, ack_kind, ack_seq)?;
            }
        }
        Ok(())
    }

    pub fn handle_checkbox_click(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
    ) -> io::Result<()> {
        let state = self.daemon.get(source_qid).unwrap();
        let is_controlled = state.is_controlled_checkbox();
        let checked = state.checked().unwrap_or(false);
        let new_checked = !checked;
        let wants_change = state.app_wants_event(&EventKind::Change);
        let change_seq = if wants_change {
            Some(self.daemon.next_seq("change"))
        } else {
            None
        };

        if is_controlled {
            let mut em = Emitter::new(&mut self.stdout);
            em.frame(|em| {
                byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                if let Some(seq) = change_seq {
                    byo_write!(em, !change {seq} {source_qid} checked={new_checked.to_string()})?;
                }
                Ok(())
            })?;
        } else {
            // Uncontrolled: toggle internal state, patch visuals, emit event
            let state = self.daemon.get_mut(source_qid).unwrap();
            if let KindState::Checkbox { checked, .. } = &mut state.kind_state {
                *checked = Some(new_checked);
            }

            let daemon = &self.daemon;
            let state = daemon.get(source_qid).unwrap();
            let mut em = Emitter::new(&mut self.stdout);
            em.frame(|em| {
                byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
                emit_visual_patch(em, state)?;
                if let Some(seq) = change_seq {
                    byo_write!(em, !change {seq} {source_qid} checked={new_checked.to_string()})?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub fn handle_slider_pointer(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        props: &[Prop],
        source_qid: &str,
        request_capture: bool,
    ) -> io::Result<()> {
        // x = pointer position relative to the dispatch element (track)
        // width = dispatch element's computed width
        byo_read_props!(props, x: f64 = "x", width: f64 = "width");

        let state = self.daemon.get(source_qid).unwrap();
        let min = state.slider_min();
        let max = state.slider_max();

        // Compute raw value from pointer position
        let ratio = if width > 0.0 {
            (x / width).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw_value = min + ratio * (max - min);
        self.drag_slider(ack_kind, ack_seq, source_qid, raw_value, request_capture)
    }

    /// Someone drags a slider to this value, or close to it.
    pub fn drag_slider(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        raw_value: f64,
        request_capture: bool,
    ) -> io::Result<()> {
        let state = self.daemon.get(source_qid).unwrap();
        let is_controlled = state.is_controlled_slider();
        let wants_input = state.app_wants_event(&EventKind::Input);
        let prev_value = state.slider_position();
        let snapped = state.slider_value_at(raw_value);

        // Skip if value hasn't changed (reduces pipe traffic during drag)
        let value_changed = prev_value.is_none_or(|v| (v - snapped).abs() > f64::EPSILON);

        if let Some(state) = self.daemon.get_mut(source_qid)
            && let KindState::Slider { drag_value, .. } = &mut state.kind_state
        {
            *drag_value = Some(snapped);
        }

        if is_controlled {
            if wants_input && value_changed {
                let input_seq = self.daemon.next_seq("input");
                let mut em = Emitter::new(&mut self.stdout);
                em.frame(|em| {
                    byo_write!(em,
                        !ack {ack_kind} {ack_seq} handled=true
                            if request_capture { capture=true }
                    )?;
                    byo_write!(em, !input {input_seq} {source_qid} value={snapped.to_string()})
                })?;
            } else {
                let mut em = Emitter::new(&mut self.stdout);
                em.frame(|em| {
                    byo_write!(em,
                        !ack {ack_kind} {ack_seq} handled=true
                            if request_capture { capture=true }
                    )
                })?;
            }
        } else if value_changed {
            // Uncontrolled: update internal state, patch visuals, emit input
            let state = self.daemon.get_mut(source_qid).unwrap();
            if let KindState::Slider { value, .. } = &mut state.kind_state {
                *value = Some(snapped);
            }
            let input_seq = if wants_input {
                Some(self.daemon.next_seq("input"))
            } else {
                None
            };

            let daemon = &self.daemon;
            let state = daemon.get(source_qid).unwrap();
            let mut em = Emitter::new(&mut self.stdout);
            em.frame(|em| {
                byo_write!(em,
                    !ack {ack_kind} {ack_seq} handled=true
                        if request_capture { capture=true }
                )?;
                emit_visual_patch(em, state)?;
                if let Some(seq) = input_seq {
                    byo_write!(em, !input {seq} {source_qid} value={snapped.to_string()})?;
                }
                Ok(())
            })?;
        } else {
            let mut em = Emitter::new(&mut self.stdout);
            em.frame(|em| {
                byo_write!(em,
                    !ack {ack_kind} {ack_seq} handled=true
                        if request_capture { capture=true }
                )
            })?;
        }

        Ok(())
    }
}
