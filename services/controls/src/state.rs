//! Control state tracking — maps source qualified IDs to control state,
//! reverse maps expansion IDs to source IDs, and manages event sequence counters.

use std::collections::HashMap;

use byo::events::EventSubscriptionSet;
use byo::protocol::EventKind;

use crate::fit::Fit;

/// The kind of control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Button,
    ButtonGroup,
    Checkbox,
    Slider,
    Scrollbar,
    ScrollView,
}

impl ControlKind {
    /// Expansion sub-element suffixes for this control kind.
    /// Used for registering/removing reverse ID mappings.
    pub fn expansion_suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Button => &["root", "label"],
            Self::ButtonGroup => &["root"],
            Self::Checkbox => &["root", "box", "check", "label"],
            Self::Slider => &[
                "root", "track", "line", "rest", "done", "fill", "knob", "header", "label", "value",
            ],
            Self::Scrollbar => &[
                "root", "track", "thumb", "less", "more", "knob", "start", "end",
            ],
            Self::ScrollView => &["root", "viewport", "scrollbar-y", "scrollbar-x"],
        }
    }
}

/// Kind-specific state for a control instance.
#[derive(Debug)]
pub enum KindState {
    ButtonGroup,
    Button {
        hover: bool,
        pressed: bool,
    },
    Checkbox {
        hover: bool,
        pressed: bool,
        checked: Option<bool>,
    },
    Slider {
        hover: bool,
        pressed: bool,
        value: Option<f64>,
        /// Where the user has dragged it to, which the app may not follow.
        drag_value: Option<f64>,
    },
    Scrollbar {
        thumb_hover: bool,
        thumb_pressed: bool,
        track_hover: bool,
        /// Drag start position (viewport-relative client-x/y coordinates).
        drag_start_pos: f64,
        drag_start_scroll: f64,
        /// The same across the scroll bar.
        drag_start_cross: f64,
        /// Track pixel size at drag start (derived from thumb pixel size / thumb_pct).
        drag_track_size: f64,
        content_size: f64,
        viewport_size: f64,
        /// Overscroll overflow amount (negative = past start, positive = past end).
        scroll_overflow: f64,
        /// Whether the scrollbar is currently faded in (modern style auto-hide).
        fade_visible: bool,
        /// Which button at its ends is pressed: that towards the end, or the other one.
        arrow: Option<bool>,
        /// Where the track is pressed, from 0 to 1. The thumb goes there page by page.
        page_to: Option<f64>,
    },
    ScrollView {
        scroll_x: f64,
        scroll_y: f64,
        /// Which of its bars are needed
        fit: Fit,
    },
}

impl KindState {
    /// Return the `ControlKind` discriminant for this state.
    pub fn kind(&self) -> ControlKind {
        match self {
            Self::Button { .. } => ControlKind::Button,
            Self::ButtonGroup => ControlKind::ButtonGroup,
            Self::Checkbox { .. } => ControlKind::Checkbox,
            Self::Slider { .. } => ControlKind::Slider,
            Self::Scrollbar { .. } => ControlKind::Scrollbar,
            Self::ScrollView { .. } => ControlKind::ScrollView,
        }
    }
}

/// Parse a number from a prop. Infinity and NaN don't count: arithmetic on them
/// gives nothing useful, and `clamp` panics.
pub fn number(value: &str) -> Option<f64> {
    value.parse().ok().filter(|v: &f64| v.is_finite())
}

/// Derive the prefix for a control's expansion IDs from its source ID.
///
/// Expansion objects all live in this daemon's own namespace, so the prefix has
/// to include the source client: otherwise `app1:save` and `app2:save` would
/// both expand to `save-root`. Underscores in the client name are doubled, which
/// makes the `_-` separator unambiguous (`a_-b:c` and `a:b_-c` stay distinct).
pub fn expansion_prefix(source_qid: &str) -> String {
    match source_qid.split_once(':') {
        Some((client, local)) => format!("{}_-{local}", client.replace('_', "__")),
        None => source_qid.to_owned(),
    }
}

/// The local part of a qualified ID (after ':').
fn local_part(qid: &str) -> &str {
    qid.split_once(':').map_or(qid, |(_, local)| local)
}

/// State for a single control instance.
#[derive(Debug)]
pub struct ControlState {
    /// The source qualified ID (e.g. "app:save").
    pub source_qid: String,
    /// Prefix for this control's expansion IDs, unique per source object.
    /// See [`expansion_prefix`].
    pub id_prefix: String,
    /// Semantic props from the app (label, variant, etc.).
    pub props: HashMap<String, String>,
    /// Parsed event subscriptions from the app's `events` prop.
    pub app_events: EventSubscriptionSet,
    /// Whether the control is disabled.
    pub disabled: bool,
    /// It gets the keys of someone.
    pub has_focus: bool,
    /// It was reached with a controller, and the compositor shows that around it.
    pub is_directed: bool,
    /// It is pressed with the space bar, and not with a pointer.
    is_held: bool,
    /// It is a widget of the platform instead of a drawing of ours, see `native.rs`.
    pub is_native: bool,
    /// The platform has no picture for its icon, so ours is in the widget, this large.
    pub drawn_icon: Option<f64>,
    /// Kind-specific interaction and layout state.
    pub kind_state: KindState,
}

const MIXED: &str = "mixed";

fn is_checked(value: Option<&String>) -> bool {
    value.is_none_or(|v| v != "false" && v != MIXED)
}

impl ControlState {
    /// Create a new ControlState from an expand request.
    pub fn new(kind: ControlKind, source_qid: &str, props: &HashMap<String, String>) -> Self {
        let id_prefix = expansion_prefix(source_qid);

        let app_events = props
            .get("events")
            .map(|e| EventSubscriptionSet::parse(e))
            .unwrap_or_default();

        let disabled = props.get("disabled").is_some_and(|v| v != "false");

        let kind_state = match kind {
            ControlKind::ButtonGroup => KindState::ButtonGroup,
            ControlKind::Button => KindState::Button {
                hover: false,
                pressed: false,
            },
            ControlKind::Checkbox => {
                let checked = if props.contains_key("checked") {
                    Some(is_checked(props.get("checked")))
                } else if props.contains_key("default-checked") {
                    Some(props.get("default-checked").is_none_or(|v| v != "false"))
                } else {
                    Some(false)
                };
                KindState::Checkbox {
                    hover: false,
                    pressed: false,
                    checked,
                }
            }
            ControlKind::Slider => {
                let value = if let Some(v) = props.get("value") {
                    number(v)
                } else if let Some(v) = props.get("default-value") {
                    number(v)
                } else {
                    Some(Self::default_slider_value(props))
                };
                KindState::Slider {
                    hover: false,
                    pressed: false,
                    value,
                    drag_value: None,
                }
            }
            ControlKind::Scrollbar => {
                let content_size = props
                    .get("content-size")
                    .and_then(|v| number(v))
                    .unwrap_or(0.0);
                let viewport_size = props
                    .get("viewport-size")
                    .and_then(|v| number(v))
                    .unwrap_or(0.0);
                KindState::Scrollbar {
                    thumb_hover: false,
                    thumb_pressed: false,
                    track_hover: false,
                    drag_start_pos: 0.0,
                    drag_start_cross: 0.0,
                    drag_start_scroll: 0.0,
                    drag_track_size: 0.0,
                    content_size,
                    viewport_size,
                    scroll_overflow: 0.0,
                    fade_visible: false,
                    arrow: None,
                    page_to: None,
                }
            }
            ControlKind::ScrollView => {
                let scroll_x = props.get("scroll-x").and_then(|v| number(v)).unwrap_or(0.0);
                let scroll_y = props.get("scroll-y").and_then(|v| number(v)).unwrap_or(0.0);
                KindState::ScrollView {
                    scroll_x,
                    scroll_y,
                    fit: Fit::default(),
                }
            }
        };

        Self {
            source_qid: source_qid.to_owned(),
            id_prefix,
            props: props.clone(),
            app_events,
            disabled,
            has_focus: false,
            is_directed: false,
            is_held: false,
            is_native: false,
            drawn_icon: None,
            kind_state,
        }
    }

    /// The kind of this control.
    pub fn kind(&self) -> ControlKind {
        self.kind_state.kind()
    }

    /// Whether the control is hovered (button, checkbox, slider).
    pub fn hover(&self) -> bool {
        match &self.kind_state {
            KindState::Button { hover, .. }
            | KindState::Checkbox { hover, .. }
            | KindState::Slider { hover, .. } => *hover,
            _ => false,
        }
    }

    /// Whether the control is pressed (button, checkbox, slider).
    pub fn pressed(&self) -> bool {
        match &self.kind_state {
            KindState::Button { pressed, .. }
            | KindState::Checkbox { pressed, .. }
            | KindState::Slider { pressed, .. } => *pressed,
            _ => false,
        }
    }

    /// Some of what a checkbox stands for is on, and some isn't. The next press turns on all of it.
    pub fn is_mixed(&self) -> bool {
        self.checked() == Some(false) && self.props.get("checked").is_some_and(|v| v == MIXED)
    }

    /// Internal checked state (checkbox only, None for other kinds).
    pub fn checked(&self) -> Option<bool> {
        match &self.kind_state {
            KindState::Checkbox { checked, .. } => *checked,
            _ => None,
        }
    }

    /// Internal value (slider only, None for other kinds).
    pub fn value(&self) -> Option<f64> {
        match &self.kind_state {
            KindState::Slider { value, .. } => *value,
            _ => None,
        }
    }

    /// Where a slider is for the user: at `value`, unless they drag it, or just have and the app hasn't answered yet.
    pub fn slider_position(&self) -> Option<f64> {
        match &self.kind_state {
            KindState::Slider {
                drag_value: Some(v),
                ..
            } => Some(*v),
            _ => self.value(),
        }
    }

    /// The app has had enough time to answer, so what it says counts. Returns whether that is something else.
    pub fn settle_slider(&mut self) -> bool {
        let old = self.slider_position();
        if let KindState::Slider {
            pressed: false,
            drag_value,
            ..
        } = &mut self.kind_state
        {
            *drag_value = None;
        }
        old != self.slider_position()
    }

    /// Whether the scrollbar has any active interaction (hover or drag).
    pub fn is_scrollbar_active(&self) -> bool {
        matches!(
            self.kind_state,
            KindState::Scrollbar {
                thumb_hover: true,
                ..
            } | KindState::Scrollbar {
                track_hover: true,
                ..
            } | KindState::Scrollbar {
                thumb_pressed: true,
                ..
            }
        )
    }

    /// Resolve the scrollbar style for this control.
    pub fn scrollbar_style(&self) -> &'static str {
        crate::expand::resolve_scrollbar_style(&self.props)
    }

    /// Update props and prop-derived fields for a re-expansion.
    ///
    /// Preserves interaction state (hover, pressed, thumb states, drag state)
    /// and any internal state that isn't directly derived from props (scroll
    /// position, content/viewport sizes — which may have been updated by
    /// resize events since the last expansion).
    pub fn update_props(&mut self, new_props: &HashMap<String, String>) {
        self.app_events = new_props
            .get("events")
            .map(|e| EventSubscriptionSet::parse(e))
            .unwrap_or_default();
        self.disabled = new_props.get("disabled").is_some_and(|v| v != "false");

        match &mut self.kind_state {
            KindState::Checkbox { checked, .. } => {
                // Controlled checkbox: update checked from prop
                if new_props.contains_key("checked") {
                    *checked = Some(is_checked(new_props.get("checked")));
                }
                // (Uncontrolled: keep existing internal checked state)
            }
            KindState::Slider {
                value,
                drag_value,
                pressed,
                ..
            } => {
                // Controlled slider: update value from prop
                if new_props.contains_key("value") {
                    *value = new_props.get("value").and_then(|v| number(v));
                }
                // The app has followed.
                if self.disabled || !*pressed && value == drag_value {
                    *drag_value = None;
                }
                // (Uncontrolled: keep existing internal value)
            }
            KindState::Scrollbar {
                content_size,
                viewport_size,
                ..
            } => {
                // Update content/viewport sizes from props (arrive via reduced state)
                if let Some(v) = new_props.get("content-size").and_then(|v| number(v)) {
                    *content_size = v;
                }
                if let Some(v) = new_props.get("viewport-size").and_then(|v| number(v)) {
                    *viewport_size = v;
                }
            }
            KindState::ScrollView {
                scroll_x, scroll_y, ..
            } => {
                if let Some(v) = new_props.get("scroll-x").and_then(|v| number(v)) {
                    *scroll_x = v;
                }
                if let Some(v) = new_props.get("scroll-y").and_then(|v| number(v)) {
                    *scroll_y = v;
                }
            }
            _ => {}
        }
        if self.disabled {
            self.release();
        }

        self.props = new_props.clone();
    }

    /// The space bar was pressed.
    pub fn hold(&mut self) {
        if let KindState::Button { pressed, .. } | KindState::Checkbox { pressed, .. } =
            &mut self.kind_state
        {
            *pressed = true;
            self.is_held = true;
        }
    }

    /// The space bar doesn't press it any more. Returns whether it did.
    pub fn let_go(&mut self) -> bool {
        let was_held = std::mem::take(&mut self.is_held);
        if was_held
            && let KindState::Button { pressed, .. } | KindState::Checkbox { pressed, .. } =
                &mut self.kind_state
        {
            *pressed = false;
        }
        was_held
    }

    /// Whether something shows that keys go there
    pub fn shows_focus(&self) -> bool {
        self.has_focus && !self.is_directed && !self.disabled
    }

    /// Forget hover and press. A disabled control isn't told when they end.
    pub fn release(&mut self) {
        self.is_held = false;
        match &mut self.kind_state {
            KindState::Button { hover, pressed }
            | KindState::Checkbox { hover, pressed, .. }
            | KindState::Slider { hover, pressed, .. } => {
                *hover = false;
                *pressed = false;
            }
            KindState::Scrollbar {
                thumb_hover,
                thumb_pressed,
                track_hover,
                arrow,
                page_to,
                ..
            } => {
                *arrow = None;
                *page_to = None;
                *thumb_hover = false;
                *thumb_pressed = false;
                *track_hover = false;
            }
            KindState::ButtonGroup | KindState::ScrollView { .. } => {}
        }
    }

    /// Scroll position that the app insists on, if any.
    pub fn controlled_scroll(&self, vertical: bool) -> Option<f64> {
        let name = if vertical { "scroll-y" } else { "scroll-x" };
        self.props.get(name).and_then(|v| number(v))
    }

    fn default_slider_value(props: &HashMap<String, String>) -> f64 {
        let min = props.get("min").and_then(|v| number(v)).unwrap_or(0.0);
        let max = props.get("max").and_then(|v| number(v)).unwrap_or(100.0);
        (min + max) / 2.0
    }

    /// Whether this is a controlled checkbox (app provides `checked` prop).
    pub fn is_controlled_checkbox(&self) -> bool {
        self.kind() == ControlKind::Checkbox && self.props.contains_key("checked")
    }

    /// Whether this is a controlled slider (app provides `value` prop).
    pub fn is_controlled_slider(&self) -> bool {
        self.kind() == ControlKind::Slider && self.props.contains_key("value")
    }

    /// Whether the app subscribed to a specific semantic event.
    pub fn app_wants_event(&self, kind: &EventKind) -> bool {
        // If no events prop specified, use defaults per control type
        if self.app_events.is_empty() {
            return match self.kind_state {
                KindState::Button { .. } => *kind == EventKind::Press,
                KindState::Checkbox { .. } => *kind == EventKind::Change,
                KindState::Slider { .. } => *kind == EventKind::Change || *kind == EventKind::Input,
                KindState::ScrollView { .. } => {
                    *kind == EventKind::Scroll || *kind == EventKind::Resize
                }
                KindState::ButtonGroup | KindState::Scrollbar { .. } => false,
            };
        }
        self.app_events.contains(kind)
    }

    /// Whether this control's direction is vertical (default) vs horizontal.
    pub fn is_vertical(&self) -> bool {
        self.props
            .get("direction")
            .map(|s| s.as_str())
            .unwrap_or("vertical")
            != "horizontal"
    }

    /// Whether each scroll axis is enabled, based on the `direction` prop.
    /// Returns (y_enabled, x_enabled).
    pub fn scroll_axes(&self) -> (bool, bool) {
        let direction = self
            .props
            .get("direction")
            .map(|s| s.as_str())
            .unwrap_or("vertical");
        let y = direction == "vertical" || direction == "both";
        let x = direction == "horizontal" || direction == "both";
        (y, x)
    }

    /// Which bars of a scroll-view are needed: the one at the right, and the one at the bottom
    pub fn needed_bars(&self) -> (bool, bool) {
        match &self.kind_state {
            KindState::ScrollView { fit, .. } => fit.bars,
            _ => (false, false),
        }
    }

    /// Get the slider min value.
    pub fn slider_min(&self) -> f64 {
        self.props.get("min").and_then(|v| number(v)).unwrap_or(0.0)
    }

    /// Get the slider max value, which is never less than the min value.
    pub fn slider_max(&self) -> f64 {
        self.props
            .get("max")
            .and_then(|v| number(v))
            .unwrap_or(100.0)
            .max(self.slider_min())
    }

    /// Get the slider step value.
    pub fn slider_step(&self) -> f64 {
        self.props
            .get("step")
            .and_then(|v| number(v))
            .unwrap_or(1.0)
    }

    /// Compute the slider fill percentage (0–100) from the current value.
    pub fn slider_pct(&self) -> f64 {
        self.slider_place(self.slider_position().unwrap_or(50.0))
    }

    /// Where the filled part starts and how long it is, in percent, if it doesn't start at the left (`from`)
    pub fn slider_filled(&self) -> Option<(f64, f64)> {
        let from = self.props.get("from")?.parse().ok()?;
        let (from, to) = (self.slider_place(from), self.slider_pct());
        Some((from.min(to), (from - to).abs()))
    }

    fn slider_place(&self, value: f64) -> f64 {
        let min = self.slider_min();
        let max = self.slider_max();
        if (max - min).abs() > f64::EPSILON {
            ((value - min) / (max - min) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        }
    }

    /// The value that has a line of its own, if it is one that a user can choose
    pub fn slider_mark(&self) -> Option<f64> {
        let mark = self.props.get("mark").and_then(|v| number(v))?;
        (self.slider_min()..=self.slider_max())
            .contains(&mark)
            .then_some(mark)
    }

    /// Where the line of [`Self::slider_mark`] is, in percent
    pub fn slider_mark_pct(&self) -> Option<f64> {
        self.slider_mark().map(|mark| self.slider_place(mark))
    }

    /// The value for a place that someone drags a slider to. The one with a line is easier to hit than others.
    pub fn slider_value_at(&self, raw: f64) -> f64 {
        const CLOSE: f64 = 0.025;
        let is_close =
            |mark: &f64| (raw - mark).abs() <= (self.slider_max() - self.slider_min()) * CLOSE;
        let mark = self.slider_mark().filter(is_close);
        mark.unwrap_or_else(|| self.snap_slider_value(raw))
    }

    /// Snap a value to the step grid and clamp to range.
    pub fn snap_slider_value(&self, raw: f64) -> f64 {
        let min = self.slider_min();
        let max = self.slider_max();
        let step = self.slider_step();
        let clamped = raw.clamp(min, max);
        if step > 0.0 {
            let steps = ((clamped - min) / step).round();
            let value = min + steps * step;
            // 0.3 instead of 0.30000000000000004.
            let rounded = (value * 1e9).round() / 1e9;
            let value = if value.abs() < 1e6 { rounded } else { value };
            value.clamp(min, max)
        } else {
            clamped
        }
    }
}

/// Manages all controls, reverse maps, and sequence counters.
pub struct Daemon {
    /// Maps source qualified ID → ControlState.
    pub controls: HashMap<String, ControlState>,
    /// Maps expansion local ID (e.g. "app_-save-root") → source qualified ID (e.g. "app:save").
    pub reverse: HashMap<String, String>,
    /// Per-event-type outbound sequence counters for events emitted to apps.
    pub event_seqs: HashMap<String, u64>,
    /// Scrollbar QID → parent scroll-view QID.
    scrollbar_parent: HashMap<String, String>,
    /// Scroll-view QID → (y scrollbar QID, x scrollbar QID).
    scroll_view_children: HashMap<String, (Option<String>, Option<String>)>,
}

impl Daemon {
    pub fn new() -> Self {
        Self {
            controls: HashMap::new(),
            reverse: HashMap::new(),
            event_seqs: HashMap::new(),
            scrollbar_parent: HashMap::new(),
            scroll_view_children: HashMap::new(),
        }
    }

    /// Get the next sequence number for a given event type.
    pub fn next_seq(&mut self, event_type: &str) -> u64 {
        let seq = self.event_seqs.entry(event_type.to_owned()).or_insert(0);
        let current = *seq;
        *seq += 1;
        current
    }

    /// Register a control and its expansion ID reverse mappings.
    pub fn register(&mut self, state: ControlState) {
        let source_qid = state.source_qid.clone();
        let id_prefix = state.id_prefix.clone();
        let kind = state.kind();

        // Register reverse mappings for all expansion IDs
        for suffix in kind.expansion_suffixes() {
            let expansion_id = format!("{id_prefix}-{suffix}");
            self.reverse.insert(expansion_id, source_qid.clone());
        }

        // Maintain scroll-view ↔ scrollbar index
        if kind == ControlKind::Scrollbar {
            self.link_scrollbar(&source_qid);
        } else if kind == ControlKind::ScrollView {
            self.link_scroll_view(&id_prefix, &source_qid);
        }

        self.controls.insert(source_qid, state);
    }

    /// Link a newly registered scrollbar to its parent scroll-view (if already registered).
    fn link_scrollbar(&mut self, scrollbar_qid: &str) {
        let scrollbar_local_id = local_part(scrollbar_qid);
        let (parent_prefix, is_y) = if let Some(p) = scrollbar_local_id.strip_suffix("-scrollbar-y")
        {
            (p, true)
        } else if let Some(p) = scrollbar_local_id.strip_suffix("-scrollbar-x") {
            (p, false)
        } else {
            return;
        };

        // The scrollbar was created by the scroll-view's own expansion, so its
        // local ID starts with the scroll-view's expansion prefix.
        let parent_qid = self
            .controls
            .values()
            .find(|s| s.kind() == ControlKind::ScrollView && s.id_prefix == parent_prefix)
            .map(|s| s.source_qid.clone());

        if let Some(ref parent_qid) = parent_qid {
            self.scrollbar_parent
                .insert(scrollbar_qid.to_owned(), parent_qid.clone());
            let entry = self
                .scroll_view_children
                .entry(parent_qid.clone())
                .or_insert((None, None));
            if is_y {
                entry.0 = Some(scrollbar_qid.to_owned());
            } else {
                entry.1 = Some(scrollbar_qid.to_owned());
            }
        }
    }

    /// Link a newly registered scroll-view to any already-registered child scrollbars.
    fn link_scroll_view(&mut self, scroll_view_prefix: &str, scroll_view_qid: &str) {
        let mut y_qid = None;
        let mut x_qid = None;
        for state in self.controls.values() {
            if state.kind() == ControlKind::Scrollbar
                && let local_id = local_part(&state.source_qid)
                && let Some(parent) = local_id
                    .strip_suffix("-scrollbar-y")
                    .or_else(|| local_id.strip_suffix("-scrollbar-x"))
                && parent == scroll_view_prefix
            {
                if local_id.ends_with("-y") {
                    y_qid = Some(state.source_qid.clone());
                } else {
                    x_qid = Some(state.source_qid.clone());
                }
            }
        }

        if let Some(ref qid) = y_qid {
            self.scrollbar_parent
                .insert(qid.clone(), scroll_view_qid.to_owned());
        }
        if let Some(ref qid) = x_qid {
            self.scrollbar_parent
                .insert(qid.clone(), scroll_view_qid.to_owned());
        }
        if y_qid.is_some() || x_qid.is_some() {
            self.scroll_view_children
                .insert(scroll_view_qid.to_owned(), (y_qid, x_qid));
        }
    }

    /// Look up the source qualified ID for an expansion local ID.
    pub fn resolve(&self, expansion_id: &str) -> Option<&str> {
        self.reverse.get(expansion_id).map(|s| s.as_str())
    }

    /// Get a control state by source qualified ID.
    pub fn get(&self, source_qid: &str) -> Option<&ControlState> {
        self.controls.get(source_qid)
    }

    /// Get a mutable control state by source qualified ID.
    pub fn get_mut(&mut self, source_qid: &str) -> Option<&mut ControlState> {
        self.controls.get_mut(source_qid)
    }

    /// Look up the parent scroll-view QID for a scrollbar.
    pub fn scrollbar_parent(&self, scrollbar_qid: &str) -> Option<&str> {
        self.scrollbar_parent.get(scrollbar_qid).map(|s| s.as_str())
    }

    /// Look up child scrollbar QIDs for a scroll-view.
    /// Returns (y_scrollbar_qid, x_scrollbar_qid).
    pub fn scroll_view_children(&self, scroll_view_qid: &str) -> (Option<String>, Option<String>) {
        match self.scroll_view_children.get(scroll_view_qid) {
            Some((y, x)) => (y.clone(), x.clone()),
            None => (None, None),
        }
    }

    /// Remove a control and its reverse mappings.
    pub fn remove(&mut self, source_qid: &str) {
        if let Some(state) = self.controls.remove(source_qid) {
            for suffix in state.kind().expansion_suffixes() {
                let expansion_id = format!("{}-{suffix}", state.id_prefix);
                self.reverse.remove(&expansion_id);
            }
            // Clean up scroll index
            match state.kind() {
                ControlKind::Scrollbar => {
                    if let Some(parent_qid) = self.scrollbar_parent.remove(source_qid)
                        && let Some(children) = self.scroll_view_children.get_mut(&parent_qid)
                    {
                        if children.0.as_deref() == Some(source_qid) {
                            children.0 = None;
                        }
                        if children.1.as_deref() == Some(source_qid) {
                            children.1 = None;
                        }
                    }
                }
                ControlKind::ScrollView => {
                    if let Some((y_qid, x_qid)) = self.scroll_view_children.remove(source_qid) {
                        if let Some(qid) = y_qid {
                            self.scrollbar_parent.remove(&qid);
                        }
                        if let Some(qid) = x_qid {
                            self.scrollbar_parent.remove(&qid);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    pub fn expansion_prefix_includes_client() {
        let props = make_props(&[("label", "Save")]);
        let state = ControlState::new(ControlKind::Button, "app:save", &props);
        assert_eq!(state.id_prefix, "app_-save");
    }

    #[test]
    fn control_state_unqualified_id() {
        let props = make_props(&[("label", "Save")]);
        let state = ControlState::new(ControlKind::Button, "save", &props);
        assert_eq!(state.id_prefix, "save");
    }

    #[test]
    fn extreme_props_are_harmless() {
        let values = [
            "", "x", "-1", "0", "1e-300", "1e300", "NaN", "inf", "-inf", "50",
        ];
        let names = [
            "min",
            "max",
            "step",
            "value",
            "content-size",
            "viewport-size",
        ];
        let mut props = HashMap::new();
        for a in values {
            for b in values {
                for (i, name) in names.iter().enumerate() {
                    let value = [a, b][i % 2];
                    props.insert(name.to_string(), value.to_string());
                }
                props.insert("scroll-position".into(), b.into());
                for kind in [ControlKind::Slider, ControlKind::Scrollbar] {
                    let mut state = ControlState::new(kind, "app:c", &props);
                    state.update_props(&props);
                    if let KindState::Scrollbar {
                        scroll_overflow, ..
                    } = &mut state.kind_state
                    {
                        *scroll_overflow = 30.0;
                    }
                    state.snap_slider_value(5.0);
                    assert!((0.0..=100.0).contains(&state.slider_pct()));
                    let mut em = byo::emitter::Emitter::new(Vec::new());
                    crate::expand::expand_slider(&mut em, &state).unwrap();
                    crate::expand::expand_scrollbar(&mut em, &state).unwrap();
                }
            }
        }
    }

    #[test]
    fn slider_with_min_above_max() {
        let props = make_props(&[("min", "10"), ("max", "5")]);
        let state = ControlState::new(ControlKind::Slider, "app:s", &props);
        assert_eq!(state.snap_slider_value(7.0), 10.0);
    }

    #[test]
    fn button_default_events() {
        let props = make_props(&[("label", "OK")]);
        let state = ControlState::new(ControlKind::Button, "app:ok", &props);
        assert!(state.app_wants_event(&EventKind::Press));
        assert!(!state.app_wants_event(&EventKind::Change));
    }

    #[test]
    fn checkbox_default_events() {
        let props = make_props(&[("label", "Agree")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:agree", &props);
        assert!(state.app_wants_event(&EventKind::Change));
        assert!(!state.app_wants_event(&EventKind::Press));
    }

    #[test]
    fn explicit_events_override_defaults() {
        let props = make_props(&[("label", "OK"), ("events", "press, hover")]);
        let state = ControlState::new(ControlKind::Button, "app:ok", &props);
        assert!(state.app_wants_event(&EventKind::Press));
        assert!(state.app_events.contains(&EventKind::from_wire("hover")));
        assert!(!state.app_wants_event(&EventKind::Change));
    }

    #[test]
    fn controlled_checkbox() {
        let props = make_props(&[("label", "Check"), ("checked", "true")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:check", &props);
        assert!(state.is_controlled_checkbox());
        assert_eq!(state.checked(), Some(true));
    }

    #[test]
    fn uncontrolled_checkbox_default() {
        let props = make_props(&[("label", "Check"), ("default-checked", "true")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:check", &props);
        assert!(!state.is_controlled_checkbox());
        assert_eq!(state.checked(), Some(true));
    }

    #[test]
    fn uncontrolled_checkbox_no_default() {
        let props = make_props(&[("label", "Check")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:check", &props);
        assert!(!state.is_controlled_checkbox());
        assert_eq!(state.checked(), Some(false));
    }

    #[test]
    fn slider_default_value() {
        let props = make_props(&[("label", "Volume")]);
        let state = ControlState::new(ControlKind::Slider, "app:vol", &props);
        assert_eq!(state.value(), Some(50.0));
    }

    #[test]
    fn slider_custom_range() {
        let props = make_props(&[("label", "Vol"), ("min", "10"), ("max", "20")]);
        let state = ControlState::new(ControlKind::Slider, "app:vol", &props);
        assert_eq!(state.value(), Some(15.0));
    }

    #[test]
    fn snap_slider_value() {
        let props = make_props(&[
            ("label", "Vol"),
            ("min", "0"),
            ("max", "100"),
            ("step", "10"),
        ]);
        let state = ControlState::new(ControlKind::Slider, "app:vol", &props);
        assert_eq!(state.snap_slider_value(43.0), 40.0);
        assert_eq!(state.snap_slider_value(47.0), 50.0);
        assert_eq!(state.snap_slider_value(-5.0), 0.0);
        assert_eq!(state.snap_slider_value(105.0), 100.0);
    }

    #[test]
    fn slider_with_a_mark() {
        let all = [("min", "0.7"), ("max", "3.7"), ("step", "0.05")];
        let state = |mark| {
            let props = make_props(&[all[0], all[1], all[2], ("mark", mark)]);
            ControlState::new(ControlKind::Slider, "app:scale", &props)
        };
        // Not one of the steps
        let slider = state("1.333");
        assert_eq!(slider.slider_value_at(1.39), 1.333);
        assert_eq!(slider.slider_value_at(1.27), 1.333);
        assert_eq!(slider.slider_value_at(1.44), 1.45);
        assert_eq!(slider.slider_mark_pct().map(f64::round), Some(21.0));
        // Nobody could choose that.
        assert_eq!(state("9").slider_mark(), None);
        assert_eq!(state("9").slider_value_at(3.69), 3.7);
        assert_eq!(state("x").slider_mark(), None);
    }

    #[test]
    fn daemon_register_and_resolve() {
        let mut daemon = Daemon::new();
        let props = make_props(&[("label", "Save")]);
        let state = ControlState::new(ControlKind::Button, "app:save", &props);
        daemon.register(state);

        assert_eq!(daemon.resolve("app_-save-root"), Some("app:save"));
        assert_eq!(daemon.resolve("app_-save-label"), Some("app:save"));
        assert!(daemon.resolve("app_-save-box").is_none()); // not a button suffix
    }

    #[test]
    fn same_local_id_in_two_apps_resolves_separately() {
        let mut daemon = Daemon::new();
        let props = make_props(&[]);
        for qid in ["app1:save", "app2:save"] {
            daemon.register(ControlState::new(ControlKind::Button, qid, &props));
        }
        assert_eq!(daemon.resolve("app1_-save-root"), Some("app1:save"));
        assert_eq!(daemon.resolve("app2_-save-root"), Some("app2:save"));
    }

    #[test]
    pub fn expansion_prefix_is_unambiguous() {
        let qids = ["a:b_-c", "a_-b:c", "a_:b", "a:_b", "a:-b", "a-:b", "a__:b"];
        let prefixes: std::collections::HashSet<_> =
            qids.iter().map(|q| expansion_prefix(q)).collect();
        assert_eq!(prefixes.len(), qids.len(), "{prefixes:?}");
    }

    #[test]
    fn daemon_remove_cleans_reverse() {
        let mut daemon = Daemon::new();
        let props = make_props(&[("label", "Check")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:check", &props);
        daemon.register(state);

        assert!(daemon.resolve("app_-check-root").is_some());
        daemon.remove("app:check");
        assert!(daemon.resolve("app_-check-root").is_none());
        assert!(daemon.get("app:check").is_none());
    }

    #[test]
    fn daemon_seq_counter() {
        let mut daemon = Daemon::new();
        assert_eq!(daemon.next_seq("press"), 0);
        assert_eq!(daemon.next_seq("press"), 1);
        assert_eq!(daemon.next_seq("change"), 0);
        assert_eq!(daemon.next_seq("press"), 2);
    }

    #[test]
    fn disabled_state() {
        let props = make_props(&[("label", "OK"), ("disabled", "")]);
        let state = ControlState::new(ControlKind::Button, "app:ok", &props);
        assert!(state.disabled);
    }

    #[test]
    fn scroll_view_scrollbar_index() {
        let mut daemon = Daemon::new();

        // Register scroll-view first, then scrollbars
        let sv_props = make_props(&[("height", "400")]);
        daemon.register(ControlState::new(
            ControlKind::ScrollView,
            "app:content",
            &sv_props,
        ));

        let sb_y_props = make_props(&[
            ("direction", "vertical"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        daemon.register(ControlState::new(
            ControlKind::Scrollbar,
            "controls:app_-content-scrollbar-y",
            &sb_y_props,
        ));

        let sb_x_props = make_props(&[
            ("direction", "horizontal"),
            ("content-size", "2000"),
            ("viewport-size", "500"),
        ]);
        daemon.register(ControlState::new(
            ControlKind::Scrollbar,
            "controls:app_-content-scrollbar-x",
            &sb_x_props,
        ));

        // Forward lookup: scroll-view → scrollbars
        let (y, x) = daemon.scroll_view_children("app:content");
        assert_eq!(y.as_deref(), Some("controls:app_-content-scrollbar-y"));
        assert_eq!(x.as_deref(), Some("controls:app_-content-scrollbar-x"));

        // Reverse lookup: scrollbar → scroll-view
        assert_eq!(
            daemon.scrollbar_parent("controls:app_-content-scrollbar-y"),
            Some("app:content")
        );
        assert_eq!(
            daemon.scrollbar_parent("controls:app_-content-scrollbar-x"),
            Some("app:content")
        );

        // Remove scrollbar-y → parent index updated
        daemon.remove("controls:app_-content-scrollbar-y");
        let (y, x) = daemon.scroll_view_children("app:content");
        assert_eq!(y, None);
        assert_eq!(x.as_deref(), Some("controls:app_-content-scrollbar-x"));
        assert!(
            daemon
                .scrollbar_parent("controls:app_-content-scrollbar-y")
                .is_none()
        );

        // Remove scroll-view → remaining scrollbar index cleaned
        daemon.remove("app:content");
        assert!(
            daemon
                .scrollbar_parent("controls:app_-content-scrollbar-x")
                .is_none()
        );
    }

    #[test]
    fn scroll_view_scrollbar_index_reverse_order() {
        let mut daemon = Daemon::new();

        // Register scrollbar first, then scroll-view (tests late linking)
        let sb_props = make_props(&[
            ("direction", "vertical"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        daemon.register(ControlState::new(
            ControlKind::Scrollbar,
            "controls:app_-list-scrollbar-y",
            &sb_props,
        ));

        // No parent yet
        assert!(
            daemon
                .scrollbar_parent("controls:app_-list-scrollbar-y")
                .is_none()
        );

        // Register scroll-view — should link retroactively
        let sv_props = make_props(&[("height", "300")]);
        daemon.register(ControlState::new(
            ControlKind::ScrollView,
            "app:list",
            &sv_props,
        ));

        assert_eq!(
            daemon.scrollbar_parent("controls:app_-list-scrollbar-y"),
            Some("app:list")
        );
        let (y, _) = daemon.scroll_view_children("app:list");
        assert_eq!(y.as_deref(), Some("controls:app_-list-scrollbar-y"));
    }
}
