//! Scroll views and their bars: where they are, how large the thumb is, and what happens if someone uses them.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, MessageKind, Prop};
use byo::{byo_read_props, byo_write};
use tracing::debug;

use byo_kit::mirror;

use crate::expand::page_step;
use crate::fit::Step;
use crate::refresh::Pull;
use crate::state::{ControlKind, ControlState, Daemon, KindState, number};
use crate::{StdinHandler, ack_only, emit_visual_patch, expand, get_f64, refresh};

/// Which sub-element of a scrollbar was targeted by an event.
#[derive(Debug)]
pub enum ScrollbarTarget {
    Thumb,
    Track,
    /// The button at an end, and whether it is the one towards the end
    Arrow(bool),
    /// What goes to the start, or to the end
    End(bool),
    Other,
}

/// How far a button at the end of a scrollbar scrolls, in pixels
pub const ARROW_STEP: f64 = 40.0;

/// How far next to a scrollbar the pointer can be while someone drags the thumb. Then all is as it was before.
pub const FAR: f64 = 150.0;

/// How long until such a button does it again while it is held, in milliseconds
pub const FIRST_AGAIN: u32 = 400;

pub const AGAIN: u32 = 60;

/// Resolved scrollbar state for a scroll-view's two axes.
pub struct ScrollbarAxes {
    sb_y_qid: Option<String>,
    sb_x_qid: Option<String>,
    scroll_y_enabled: bool,
    scroll_x_enabled: bool,
    fade_y_timer: Option<String>,
    fade_x_timer: Option<String>,
}

/// Note in the props of a scroll-view what the theme says about scroll bars. Returns whether that
/// is new. `bars` is whether they are always there, and whether they are at the left.
pub fn mark_bars(
    props: &mut HashMap<String, String>,
    (always, at_left): (bool, bool),
    arrows: Option<&str>,
) -> bool {
    let mut is_new = false;
    for (name, value) in [
        (expand::ALWAYS, always.then_some("")),
        (expand::AT_LEFT, at_left.then_some("")),
        (expand::ARROWS, arrows),
    ] {
        is_new |= props.get(name).map(String::as_str) != value;
        match value {
            Some(value) => props.insert(name.to_owned(), value.to_owned()),
            None => props.remove(name),
        };
    }
    is_new
}

/// Who scrolls if someone uses a scrollbar
pub enum Scroller {
    /// The prefix of the scroll-view that it belongs to
    View(String),
    /// Whoever made the scrollbar, as it is by itself, and the number of the event that says so
    Owner(String, u64),
}

/// Have the compositor scroll a scroll-view. Its `!scroll` event tells us, and
/// then the app, where it ended up. Who has a scrollbar without one is only told where it should be.
pub fn emit_scroll_to<W: io::Write>(
    em: &mut Emitter<W>,
    scroller: &Scroller,
    vertical: bool,
    position: f64,
) -> io::Result<()> {
    match scroller {
        Scroller::View(id) => {
            let axis = if vertical { "y" } else { "x" };
            let props = [Prop::val(axis, position.to_string())];
            em.message("scroll-to", &format!("{id}-viewport"), &props)
        }
        Scroller::Owner(id, seq) => {
            let props = [Prop::val("position", position.to_string())];
            em.event("scroll", *seq, id, &props)
        }
    }
}

/// Update a child scrollbar's content/viewport dimensions and optionally scroll position.
pub fn update_scrollbar_dimensions(
    daemon: &mut Daemon,
    qid: &str,
    content_size: f64,
    viewport_size: f64,
    mut scroll_position: Option<f64>,
    overflow: Option<f64>,
) {
    let sb = daemon.get_mut(qid).unwrap();
    if let KindState::Scrollbar {
        content_size: cs,
        viewport_size: vs,
        scroll_overflow: so,
        thumb_pressed,
        ..
    } = &mut sb.kind_state
    {
        *cs = content_size;
        *vs = viewport_size;
        if let Some(overflow) = overflow {
            *so = overflow;
        }
        // While it is dragged, this is only what became of earlier positions.
        if *thumb_pressed {
            scroll_position = None;
        }
    }
    sb.props
        .insert("content-size".to_string(), content_size.to_string());
    sb.props
        .insert("viewport-size".to_string(), viewport_size.to_string());
    if let Some(pos) = scroll_position {
        sb.props
            .insert("scroll-position".to_string(), pos.to_string());
    }
}

/// Fade-in a modern scrollbar and return its timer ID (for arming the fade-out timer).
pub fn fade_in_scrollbar(daemon: &mut Daemon, qid: &str) -> Option<String> {
    let sb = daemon.get_mut(qid).unwrap();
    if sb.scrollbar_style() == "modern" {
        if let KindState::Scrollbar { fade_visible, .. } = &mut sb.kind_state {
            *fade_visible = true;
        }
        Some(format!("{}-fade", sb.id_prefix))
    } else {
        None
    }
}

/// Emit scrollbar patches and arm fade-out timers for the given axes.
pub fn emit_scrollbar_patches_and_timers<W: io::Write>(
    em: &mut Emitter<W>,
    daemon: &Daemon,
    axes: &ScrollbarAxes,
) -> io::Result<()> {
    if axes.scroll_y_enabled
        && let Some(qid) = &axes.sb_y_qid
        && let Some(sb_state) = daemon.get(qid)
    {
        emit_visual_patch(em, sb_state)?;
    }
    if axes.scroll_x_enabled
        && let Some(qid) = &axes.sb_x_qid
        && let Some(sb_state) = daemon.get(qid)
    {
        emit_visual_patch(em, sb_state)?;
    }
    if let Some(timer_id) = &axes.fade_y_timer {
        byo_write!(em, +timer {timer_id.as_str()} delay=2000)?;
    }
    if let Some(timer_id) = &axes.fade_x_timer {
        byo_write!(em, +timer {timer_id.as_str()} delay=2000)?;
    }
    Ok(())
}

/// Note how large a scroll-view and its content are, from top to bottom and from left to right.
pub fn measure_bars(state: &mut ControlState, content: (f64, f64), view: (f64, f64)) -> Step {
    let axes = state.scroll_axes();
    let takes_space = expand::bar_style(&state.props, "scrollbar") == "classic";
    let fits = state.props.contains_key("fits");
    match &mut state.kind_state {
        KindState::ScrollView { fit, .. } => fit.measure(content, view, axes, takes_space, fits),
        _ => Step::Nothing,
    }
}

/// Show or hide the bars of a scroll-view, or come back to it later.
pub fn emit_step<W: io::Write>(
    em: &mut Emitter<W>,
    daemon: &Daemon,
    view: &str,
    step: Option<Step>,
) -> io::Result<()> {
    let Some(state) = daemon.get(view) else {
        return Ok(());
    };
    match step.unwrap_or(Step::Nothing) {
        Step::Nothing => Ok(()),
        Step::Changed => emit_visual_patch(em, state),
        Step::Wait => {
            let timer = format!("{}-bars", state.id_prefix);
            byo_write!(em, +timer {timer.as_str()} delay=500)
        }
        Step::Hold => {
            let timer = format!("{}-bars", state.id_prefix);
            byo_write!(em, +timer {timer.as_str()} delay=150)
        }
    }
}

impl StdinHandler {
    /// Determine if the event target is a scrollbar sub-element and which one.
    pub fn scrollbar_target_kind(id_prefix: &str, expansion_id: &str) -> ScrollbarTarget {
        match expansion_id.strip_prefix(id_prefix) {
            Some("-thumb" | "-knob") => ScrollbarTarget::Thumb,
            Some("-track") => ScrollbarTarget::Track,
            Some("-less") => ScrollbarTarget::Arrow(false),
            Some("-more") => ScrollbarTarget::Arrow(true),
            Some("-start") => ScrollbarTarget::End(false),
            Some("-end") => ScrollbarTarget::End(true),
            _ => ScrollbarTarget::Other,
        }
    }

    pub fn handle_scrollbar_thumb_drag(
        &mut self,
        ack_kind: &str,
        ack_seq: u64,
        source_qid: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let client_x = mirror::across(props).unwrap_or(0.0);
        let client_y = mirror::down(props).unwrap_or(0.0);
        let state = self.daemon.get(source_qid).unwrap();

        let is_vertical = state.is_vertical();
        let current_pos = if is_vertical { client_y } else { client_x };

        let KindState::Scrollbar {
            content_size,
            viewport_size,
            drag_start_pos,
            drag_start_cross,
            drag_start_scroll,
            drag_track_size,
            ..
        } = &state.kind_state
        else {
            unreachable!()
        };
        // Only where the buttons are at both ends, people know it like that.
        let across = if is_vertical { client_x } else { client_y };
        let arrows = state.props.get(expand::ARROWS);
        let is_far = expand::has_arrows(state)
            && arrows.is_some_and(|v| v != expand::TOGETHER && v != expand::ON_KNOB)
            && (across - drag_start_cross).abs() > FAR;
        let content_size = *content_size;
        let viewport_size = *viewport_size;
        let drag_start_pos = *drag_start_pos;
        let drag_start_scroll = *drag_start_scroll;

        let max_scroll = (content_size - viewport_size).max(0.0);

        // Use the track size captured at drag start (stable, not affected by capture)
        let track_size = *drag_track_size;

        // Compute scroll-per-pixel ratio
        let thumb_pct = if content_size > 0.0 {
            (viewport_size / content_size).clamp(0.05, 1.0)
        } else {
            1.0
        };
        let thumb_size = track_size * thumb_pct;
        let scrollable_track = track_size - thumb_size;

        let new_scroll = if is_far {
            drag_start_scroll.clamp(0.0, max_scroll)
        } else if scrollable_track > 0.0 {
            let scroll_per_pixel = max_scroll / scrollable_track;
            let delta = current_pos - drag_start_pos;
            (drag_start_scroll + delta * scroll_per_pixel)
                .min(max_scroll)
                .max(0.0)
        } else {
            0.0
        };

        let scroller = self.scroll_to(source_qid, new_scroll);
        let state = self.daemon.get(source_qid).unwrap();
        debug!(
            "thumb_drag: scrollbar={source_qid} content={content_size:.0} viewport={viewport_size:.0} \
             track={track_size:.0} drag_start={drag_start_pos:.1} current={current_pos:.1} \
             start_scroll={drag_start_scroll:.1} new_scroll={new_scroll:.1}",
        );
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;
            emit_visual_patch(em, state)?;
            emit_scroll_to(em, &scroller, is_vertical, new_scroll)
        })
    }

    /// Answer a press that we have to know the end of.
    pub fn hold(&mut self, ack_kind: &str, ack_seq: u64) -> io::Result<()> {
        let ack = [Prop::val("handled", "true"), Prop::val("capture", "true")];
        Emitter::new(&mut self.stdout).frame(|em| em.ack(ack_kind, ack_seq, &ack))
    }

    /// Scroll a bit while a button at the end of a scrollbar is held, or by a page while its track is, and
    /// again after `delay`.
    pub fn scroll_while_held(&mut self, source_qid: &str, delay: u32) -> io::Result<()> {
        let Some(state) = self.daemon.get(source_qid) else {
            return Ok(());
        };
        let KindState::Scrollbar {
            content_size,
            viewport_size,
            arrow,
            page_to,
            ..
        } = &state.kind_state
        else {
            return Ok(());
        };
        let step = match (arrow, page_to) {
            (Some(true), _) => ARROW_STEP,
            (Some(false), _) => -ARROW_STEP,
            (None, Some(at)) => page_step(state, *at),
            (None, None) => 0.0,
        };
        if step == 0.0 {
            return Ok(());
        }
        let most = (content_size - viewport_size).max(0.0);
        let now = get_f64(&state.props, "scroll-position", 0.0);
        let position = (now + step).clamp(0.0, most);
        let is_vertical = state.is_vertical();
        let timer = format!("{}-again", state.id_prefix);
        let scroller = self.scroll_to(source_qid, position);
        let Some(state) = self.daemon.get(source_qid) else {
            return Ok(());
        };
        Emitter::new(&mut self.stdout).frame(|em| {
            emit_visual_patch(em, state)?;
            emit_scroll_to(em, &scroller, is_vertical, position)?;
            em.upsert("timer", &timer, &[Prop::val("delay", delay.to_string())])
        })
    }

    /// Note that the user wants a scrollbar somewhere. Returns who has to be told.
    pub fn scroll_to(&mut self, scrollbar: &str, position: f64) -> Scroller {
        let parent = self.daemon.scrollbar_parent(scrollbar).map(str::to_owned);
        let id = parent.as_ref().and_then(|p| self.daemon.get(p));
        let scroller = match id.map(|s| s.id_prefix.clone()) {
            Some(view) => Scroller::View(view),
            None => Scroller::Owner(scrollbar.to_owned(), self.daemon.next_seq("scroll")),
        };
        let state = self.daemon.get(scrollbar);
        let vertical = state.is_some_and(|s| s.is_vertical());
        // If the app controls the position, the thumb moves when the app says so.
        let controlled = parent.is_some_and(|p| {
            let state = self.daemon.get(&p);
            state.is_some_and(|s| s.controlled_scroll(vertical).is_some())
        });
        if !controlled && let Some(state) = self.daemon.get_mut(scrollbar) {
            let position = position.to_string();
            state.props.insert("scroll-position".to_string(), position);
        }
        scroller
    }

    /// `.scrolled` for a scrollbar that is by itself: whoever made it has scrolled what it is for. With props, this would
    /// be an expansion each time, which holds back what comes after it.
    pub fn on_scrolled_message(&mut self, id: &str, props: &[Prop]) -> io::Result<()> {
        if self.daemon.scrollbar_parent(id).is_some() {
            return Ok(());
        }
        let Some(state) = self.daemon.get(id) else {
            return Ok(());
        };
        let KindState::Scrollbar {
            content_size,
            viewport_size,
            ..
        } = state.kind_state
        else {
            return Ok(());
        };
        let before = get_f64(&state.props, "scroll-position", 0.0);
        let value = |name| byo_kit::props::get(props, name).and_then(number);
        let size = |name, before| value(name).unwrap_or(before).max(0.0);
        let (content, view) = (
            size("content", content_size),
            size("viewport", viewport_size),
        );
        let position = value("position").unwrap_or(before);
        update_scrollbar_dimensions(&mut self.daemon, id, content, view, Some(position), None);
        // Like those of a scroll-view, it is only seen for a while, but not each time the content gets longer.
        let has_come = content > view && content_size <= viewport_size;
        let fades = match has_come || (position - before).abs() > 0.5 {
            true => fade_in_scrollbar(&mut self.daemon, id),
            false => None,
        };
        let Some(state) = self.daemon.get(id) else {
            return Ok(());
        };
        Emitter::new(&mut self.stdout).frame(|em| {
            emit_visual_patch(em, state)?;
            match &fades {
                Some(timer) => byo_write!(em, +timer {timer.as_str()} delay=2000),
                None => Ok(()),
            }
        })
    }

    pub fn on_scroll(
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
        if state.kind() != ControlKind::ScrollView {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        // The compositor owns scroll state — read the authoritative clamped
        // position and dimensions from the event props.
        byo_read_props!(props,
            scroll_y: f64 = "scroll-y",
            scroll_x: f64 = "scroll-x",
            content_height: f64 = "content-height",
            content_width: f64 = "content-width",
            viewport_height: f64 = "viewport-height",
            viewport_width: f64 = "viewport-width",
            overflow_y: f64 = "scroll-overflow-y",
            overflow_x: f64 = "scroll-overflow-x",
            delta_y: f64 = "delta-y",
            delta_x: f64 = "delta-x",
        );

        // One around another gets what that one doesn't need, but the sizes aren't its own then.
        if let KindState::ScrollView { fit, .. } = &state.kind_state
            && !fit.is_view((viewport_height, viewport_width))
        {
            return self.answer(ack_kind, ack_seq, false.into());
        }

        let (scroll_y_enabled, scroll_x_enabled) = state.scroll_axes();

        let max_y = (content_height - viewport_height).max(0.0);
        let max_x = (content_width - viewport_width).max(0.0);
        let at_bounds = if delta_x.abs() > delta_y.abs() {
            // Others can have it if this doesn't move that way, such as to swipe a page away.
            !scroll_x_enabled
                || (delta_x > 0.0 && scroll_x <= 0.0)
                || (delta_x < 0.0 && scroll_x >= max_x)
        } else if scroll_y_enabled {
            (delta_y > 0.0 && scroll_y <= 0.0) || (delta_y < 0.0 && scroll_y >= max_y)
        } else if scroll_x_enabled {
            (delta_x > 0.0 && scroll_x <= 0.0) || (delta_x < 0.0 && scroll_x >= max_x)
        } else {
            true
        };

        debug!(
            "on_scroll: scroll_y={scroll_y:.1} scroll_x={scroll_x:.1} content={content_width:.0}x{content_height:.0} viewport={viewport_width:.0}x{viewport_height:.0} at_bounds={at_bounds}"
        );

        let wants_scroll = state.app_wants_event(&EventKind::Scroll);
        // Where it really is, if the app decides about it.
        let shown_x = state.controlled_scroll(false).unwrap_or(scroll_x);
        let shown_y = state.controlled_scroll(true).unwrap_or(scroll_y);

        // Update scroll-view state from compositor-authoritative position
        let state = self.daemon.get_mut(source_qid).unwrap();
        if let KindState::ScrollView {
            scroll_x: sx,
            scroll_y: sy,
            ..
        } = &mut state.kind_state
        {
            *sy = shown_y;
            *sx = shown_x;
        }

        let scroll_seq = if wants_scroll {
            Some(self.daemon.next_seq("scroll"))
        } else {
            None
        };

        // Update scrollbar internal state directly (avoids re-expand via @scrollbar)
        let (sb_y_qid, sb_x_qid) = self.daemon.scroll_view_children(source_qid);
        if scroll_y_enabled && let Some(ref qid) = sb_y_qid {
            update_scrollbar_dimensions(
                &mut self.daemon,
                qid,
                content_height,
                viewport_height,
                Some(shown_y),
                Some(overflow_y),
            );
        }
        if scroll_x_enabled && let Some(ref qid) = sb_x_qid {
            update_scrollbar_dimensions(
                &mut self.daemon,
                qid,
                content_width,
                viewport_width,
                Some(shown_x),
                Some(overflow_x),
            );
        }

        // Fade-in: make modern scrollbars visible on scroll and arm hide timer
        let axes = ScrollbarAxes {
            fade_y_timer: if scroll_y_enabled && let Some(ref qid) = sb_y_qid {
                fade_in_scrollbar(&mut self.daemon, qid)
            } else {
                None
            },
            fade_x_timer: if scroll_x_enabled && let Some(ref qid) = sb_x_qid {
                fade_in_scrollbar(&mut self.daemon, qid)
            } else {
                None
            },
            sb_y_qid,
            sb_x_qid,
            scroll_y_enabled,
            scroll_x_enabled,
        };
        let step = self.daemon.get_mut(source_qid).map(|state| {
            measure_bars(
                state,
                (content_height, content_width),
                (viewport_height, viewport_width),
            )
        });

        if !at_bounds {
            self.sidebars
                .on_scrolled(&mut self.stdout, &mut self.daemon, props)?;
        }

        if scroll_y_enabled {
            self.on_pull(source_qid, props, -overflow_y)?;
        }

        let daemon = &self.daemon;
        let handled = if at_bounds { "false" } else { "true" };

        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled={handled})?;

            emit_scrollbar_patches_and_timers(em, daemon, &axes)?;
            emit_step(em, daemon, source_qid, step)?;

            // Forward passive scroll event to app
            if let Some(seq) = scroll_seq {
                byo_write!(em,
                    !scroll {seq} {source_qid}
                        scroll-x={scroll_x.to_string()}
                        scroll-y={scroll_y.to_string()}
                )?;
            }

            Ok(())
        })
    }

    /// Fingers have scrolled something, and are so far beyond its start now.
    pub fn on_pull(&mut self, view: &str, props: &[Prop], beyond: f64) -> io::Result<()> {
        byo_read_props!(props, phase: String = "phase", seat: String = "seat");
        let can = |s: &&mut ControlState| refresh::can(&s.props) && !refresh::is_busy(&s.props);
        let Some(state) = self.daemon.get_mut(view).filter(can) else {
            return Ok(());
        };
        let Some(pull) = self.pulls.moved(view, &phase, beyond) else {
            return Ok(());
        };
        if let Pull::To(beyond) = pull {
            return Emitter::new(&mut self.stdout).frame(|em| refresh::patch(em, state, beyond));
        }
        state.props.insert(refresh::ASKED.to_owned(), String::new());
        // The scroll-view of a list is ours.
        let owner = self.lists.owner_of(view);
        let owner = owner.unwrap_or_else(|| view.to_owned());
        let timer = format!("{}-pulled", state.id_prefix);
        Emitter::new(&mut self.stdout).frame(|em| {
            refresh::patch(em, state, 0.0)?;
            em.upsert(
                "timer",
                &timer,
                &[Prop::val("delay", refresh::WAITS.to_string())],
            )
        })?;
        let seq = self.daemon.next_seq("refresh");
        let seat = (!seat.is_empty()).then(|| Prop::val("seat", seat));
        Emitter::new(&mut self.stdout).frame(|em| em.event("refresh", seq, &owner, seat.as_slice()))
    }

    /// The app had some time to say that it is busy.
    pub fn on_pulled(&mut self, prefix: &str) -> io::Result<()> {
        let view = self.daemon.resolve(&format!("{prefix}-viewport"));
        let view = view.map(str::to_owned);
        let state = view.and_then(|view| self.daemon.get_mut(&view));
        let Some(state) = state.filter(|s| s.props.contains_key(refresh::ASKED)) else {
            return Ok(());
        };
        state.props.remove(refresh::ASKED);
        Emitter::new(&mut self.stdout).frame(|em| refresh::patch(em, state, 0.0))
    }

    pub fn on_resize(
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
        if state.kind() != ControlKind::ScrollView {
            return ack_only(&mut self.stdout, ack_kind, ack_seq);
        }

        byo_read_props!(props,
            viewport_height: f64 = "height",
            viewport_width: f64 = "width",
            content_height: f64 = "content-height",
            content_width: f64 = "content-width",
        );

        let (sv_scroll_y, sv_scroll_x) = match &state.kind_state {
            KindState::ScrollView {
                scroll_x, scroll_y, ..
            } => (*scroll_y, *scroll_x),
            _ => (0.0, 0.0),
        };
        debug!(
            "on_resize: viewport={viewport_width:.0}x{viewport_height:.0} content={content_width:.0}x{content_height:.0} scroll_y={sv_scroll_y:.1} scroll_x={sv_scroll_x:.1}"
        );

        let (scroll_y_enabled, scroll_x_enabled) = state.scroll_axes();

        let wants_resize = state.app_wants_event(&EventKind::Resize);
        let resize_seq = if wants_resize {
            Some(self.daemon.next_seq("resize"))
        } else {
            None
        };

        // Update scrollbar internal state directly (avoids re-expand via @scrollbar).
        let (sb_y_qid, sb_x_qid) = self.daemon.scroll_view_children(source_qid);
        if scroll_y_enabled && let Some(ref qid) = sb_y_qid {
            update_scrollbar_dimensions(
                &mut self.daemon,
                qid,
                content_height,
                viewport_height,
                None,
                None,
            );
        }
        if scroll_x_enabled && let Some(ref qid) = sb_x_qid {
            update_scrollbar_dimensions(
                &mut self.daemon,
                qid,
                content_width,
                viewport_width,
                None,
                None,
            );
        }

        // Fade-in: make modern scrollbars visible on resize and arm hide timer
        let axes = ScrollbarAxes {
            fade_y_timer: if scroll_y_enabled && let Some(ref qid) = sb_y_qid {
                fade_in_scrollbar(&mut self.daemon, qid)
            } else {
                None
            },
            fade_x_timer: if scroll_x_enabled && let Some(ref qid) = sb_x_qid {
                fade_in_scrollbar(&mut self.daemon, qid)
            } else {
                None
            },
            sb_y_qid,
            sb_x_qid,
            scroll_y_enabled,
            scroll_x_enabled,
        };
        let step = self.daemon.get_mut(source_qid).map(|state| {
            measure_bars(
                state,
                (content_height, content_width),
                (viewport_height, viewport_width),
            )
        });

        let daemon = &self.daemon;
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| {
            byo_write!(em, !ack {ack_kind} {ack_seq} handled=true)?;

            emit_scrollbar_patches_and_timers(em, daemon, &axes)?;
            emit_step(em, daemon, source_qid, step)?;

            // Forward resize event to app if subscribed
            if let Some(seq) = resize_seq {
                byo_write!(em,
                    !resize {seq} {source_qid}
                        width={viewport_width.to_string()}
                        height={viewport_height.to_string()}
                        content-width={content_width.to_string()}
                        content-height={content_height.to_string()}
                )?;
            }

            Ok(())
        })
    }

    /// Everything in a scroll-view has fit for a while, or its window hasn't got any higher.
    pub fn settle_bars(&mut self, view: &str) -> io::Result<()> {
        let Some(state) = self.daemon.get_mut(view) else {
            return Ok(());
        };
        let axes = state.scroll_axes();
        let is_other = match &mut state.kind_state {
            KindState::ScrollView { fit, .. } => fit.settle(axes),
            _ => false,
        };
        if !is_other {
            return Ok(());
        }
        Emitter::new(&mut self.stdout).frame(|em| emit_visual_patch(em, state))
    }

    /// Handle `.scroll-to` / `.scroll-by` messages on a scroll-view.
    ///
    /// Forwards the message to the viewport view. The compositor handles
    /// the actual scroll, clamping, and emits `!scroll` with authoritative
    /// position/dimensions — which updates the scrollbar via the existing path.
    pub fn handle_scroll_message(
        &mut self,
        kind: &MessageKind,
        target: &byo::ByteStr,
        props: &[Prop],
    ) -> io::Result<()> {
        let target_str = target.as_ref();

        let state = match self.daemon.get(target_str) {
            Some(s) if s.kind() == ControlKind::ScrollView => s,
            _ => {
                tracing::warn!("scroll message for unknown scroll-view {target_str}");
                return Ok(());
            }
        };

        let viewport_id = format!("{}-viewport", state.id_prefix);
        let mut em = Emitter::new(&mut self.stdout);
        em.frame(|em| em.message(kind.as_str(), &viewport_id, props))
    }
}
