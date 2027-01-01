//! Scroll physics — signal filter between raw OS scroll events and the BYO
//! event system. Smooths discrete events into continuous momentum, handling
//! platform differences transparently. The daemon always sees a smooth stream
//! of `!scroll` events regardless of platform.
//!
//! Architecture:
//! ```text
//! Raw OS scroll (Pointer<Scroll>) → ScrollPhysics filter → BYO !scroll events
//! ```
//!
//! On macOS, native trackpad momentum keeps arriving as `Pointer<Scroll>` with
//! decreasing deltas — the filter is transparent. On Linux / discrete wheel,
//! events arrive in bursts then stop; after a gap, the filter enters Momentum
//! phase and synthesizes smooth decreasing deltas.

use std::collections::HashMap;

use bevy::prelude::*;

/// Per-entity scroll physics state.
///
/// `scroll_x/y` is the **unclamped** source of truth — it can go negative
/// (past min) or beyond max (past end). Everything else is derived:
///   clamped  = clamp(scroll, 0, max) → written to Bevy ScrollPosition
///   overflow = scroll - clamped       → rubber_band() → visual UiTransform
#[derive(Debug)]
struct EntityScrollState {
    /// Current velocity in px/s (X axis).
    velocity_x: f64,
    /// Current velocity in px/s (Y axis).
    velocity_y: f64,
    /// Time of last raw scroll event (seconds since app start).
    last_event_time: f64,
    /// Whether synthetic momentum is active.
    momentum_active: bool,
    /// Current scroll phase.
    phase: ScrollPhase,
    /// Content dimensions (cached from last scroll event).
    content_width: f64,
    content_height: f64,
    viewport_width: f64,
    viewport_height: f64,
    /// Unclamped scroll position. Can go negative or past max for overscroll.
    scroll_x: f64,
    scroll_y: f64,
    /// Whether scrolling is enabled on each axis (from overflow configuration).
    /// When false, deltas and velocities on that axis are zeroed out.
    scroll_x_enabled: bool,
    scroll_y_enabled: bool,
    /// A finger on the screen has done it, so it goes on for longer.
    is_flicked: bool,
    /// It begins at the right, so `scroll_x` is how far it is from there. What comes in and goes out is as it moves on
    /// the screen.
    is_rtl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ScrollPhase {
    /// No scroll activity.
    Idle,
    /// User is actively scrolling (raw events arriving).
    Active,
    /// Synthetic momentum after user stops scrolling.
    Momentum,
}

impl Default for EntityScrollState {
    fn default() -> Self {
        Self {
            velocity_x: 0.0,
            velocity_y: 0.0,
            last_event_time: 0.0,
            momentum_active: false,
            phase: ScrollPhase::Idle,
            content_width: 0.0,
            content_height: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            scroll_x_enabled: true,
            scroll_y_enabled: true,
            is_flicked: false,
            is_rtl: false,
        }
    }
}

impl EntityScrollState {
    /// From how far something moves on the screen to what that is here, and back
    fn turned(&self, x: f64) -> f64 {
        if self.is_rtl { -x } else { x }
    }
    /// Max scrollable offset per axis.
    fn max_x(&self) -> f64 {
        (self.content_width - self.viewport_width).max(0.0)
    }
    fn max_y(&self) -> f64 {
        (self.content_height - self.viewport_height).max(0.0)
    }
    /// Clamped scroll position (what Bevy should use).
    fn clamped_x(&self) -> f64 {
        self.scroll_x.clamp(0.0, self.max_x())
    }
    fn clamped_y(&self) -> f64 {
        self.scroll_y.clamp(0.0, self.max_y())
    }
    /// Overflow: how far past bounds (negative = past min, positive = past max).
    /// Returns 0 if the axis is disabled (no scrolling = no overscroll).
    fn overflow_x(&self) -> f64 {
        if self.scroll_x_enabled && self.max_x() > 0.0 {
            self.scroll_x - self.clamped_x()
        } else {
            0.0
        }
    }
    fn overflow_y(&self) -> f64 {
        if self.scroll_y_enabled && self.max_y() > 0.0 {
            self.scroll_y - self.clamped_y()
        } else {
            0.0
        }
    }
    /// Stop at the ends.
    fn hold(&mut self) {
        if self.scroll_x != self.clamped_x() {
            self.scroll_x = self.clamped_x();
            self.velocity_x = 0.0;
        }
        if self.scroll_y != self.clamped_y() {
            self.scroll_y = self.clamped_y();
            self.velocity_y = 0.0;
        }
    }
    /// Whether there is meaningful overflow on either axis.
    fn has_overflow(&self) -> bool {
        self.overflow_x().abs() > OVERSCROLL_SNAP_THRESHOLD
            || self.overflow_y().abs() > OVERSCROLL_SNAP_THRESHOLD
    }
}

/// Tracks the OS-level scroll gesture lifecycle.
///
/// On macOS, a trackpad scroll gesture produces two phases:
///   Started→Moved→Ended (user input) → Started→Moved→Ended (native momentum)
///
/// We use this to:
/// 1. Know when the finger is held (suppress spring snapback)
/// 2. Filter native momentum events (use our own synthetic momentum instead)
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum GesturePhase {
    /// No active gesture.
    #[default]
    Idle,
    /// User's finger is on the trackpad (Started/Moved received).
    Touching,
    /// User lifted finger (first Ended received). Waiting to see if native
    /// momentum follows (Started) or if gesture is truly done.
    Released,
    /// OS is sending native momentum events (second Started after Released).
    /// Scroll events in this phase should be filtered out.
    NativeMomentum,
}

/// What someone sees if they scroll further than the end
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ends {
    /// Everything moves on for a bit.
    #[default]
    Bounce,
    /// It gets longer, and stays where it is at the end.
    Stretch,
    /// Only a light at the edge
    Glow,
    /// Nothing at all
    None,
}

impl Ends {
    /// From `overscroll` of the `appearance`. Without motion, there can still be a light.
    fn new(overscroll: Option<&str>, is_calm: bool) -> Self {
        match overscroll {
            Some("off") => Self::None,
            Some("glow") => Self::Glow,
            _ if is_calm => Self::None,
            Some("stretch") => Self::Stretch,
            _ => Self::Bounce,
        }
    }

    /// How far something of that size is moved on an axis, and how much larger it is, if it was pulled by `offset`
    pub fn place(self, offset: f32, size: f32) -> (f32, f32) {
        match self {
            Self::Bounce => (offset, 1.0),
            Self::Stretch if size > 0.0 => {
                let far = offset.abs() / size * STRETCHES / MOST_STRETCHED;
                let more = MOST_STRETCHED * (1.0 - (-far).exp());
                // It grows from its center, but has to stay at the edge that is pulled.
                (offset.signum() * size * more / 2.0, 1.0 + more)
            }
            _ => (0.0, 1.0),
        }
    }
}

/// How much of what is pulled makes things longer
const STRETCHES: f32 = 0.5;

/// More than that would look broken.
const MOST_STRETCHED: f32 = 0.15;

/// Resource tracking scroll physics state for all entities.
#[derive(Resource)]
pub struct ScrollPhysics {
    states: HashMap<Entity, EntityScrollState>,
    /// Current gesture phase, tracked from winit's raw TouchPhase events.
    gesture: GesturePhase,
    /// Whether the platform reliably delivers scroll touch phase events.
    /// On macOS this is hardcoded `true` (guaranteed by the OS). On other
    /// platforms it auto-detects: becomes true after we observe the first
    /// `Ended`/`Cancelled` phase, proving the platform completes gesture
    /// cycles. Until then, gesture tracking is ignored and we fall back to
    /// time-gap detection.
    phase_reliable: bool,
    /// What happens at the ends
    pub ends: Ends,
    /// What a finger on the screen does while it scrolls, which isn't a touchpad
    finger: Option<FingerPhase>,
    /// Fingers have left the touchpad, and nobody has heard of it yet. The system often goes on by itself in the same
    /// frame, but that doesn't make it any less true.
    has_lifted: bool,
}

impl Default for ScrollPhysics {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            gesture: GesturePhase::Idle,
            phase_reliable: cfg!(target_os = "macos"),
            ends: Ends::default(),
            finger: None,
            has_lifted: false,
        }
    }
}

impl ScrollPhysics {
    /// Whether the user's finger is currently on the trackpad, or on the screen.
    fn touch_held(&self) -> bool {
        self.finger == Some(FingerPhase::Move)
            || self.phase_reliable && self.gesture == GesturePhase::Touching
    }

    /// Whether native OS momentum is active and should be filtered out.
    pub fn is_native_momentum(&self) -> bool {
        self.finger.is_none() && self.phase_reliable && self.gesture == GesturePhase::NativeMomentum
    }

    /// Whether an event says that fingers have left the touchpad: the first without a delta after that. It counts once.
    pub fn take_lift(&mut self, delta: (f64, f64)) -> bool {
        delta == (0.0, 0.0) && self.finger.is_none() && std::mem::take(&mut self.has_lifted)
    }

    /// Whether it is a finger on the screen that scrolls, or was until now
    pub fn has_finger(&self) -> bool {
        self.finger.is_some()
    }

    /// A finger on the screen scrolls something, or is just being lifted.
    pub fn put_finger(&mut self, phase: FingerPhase) {
        self.finger = Some(phase);
    }

    /// The same for one event only. Returns what the finger did before, to be put back.
    pub fn replace_finger(&mut self, phase: Option<FingerPhase>) -> Option<FingerPhase> {
        std::mem::replace(&mut self.finger, phase)
    }

    /// No finger is on the screen any more. What it has moved goes on right away.
    pub fn lift_finger(&mut self) {
        self.finger = None;
        for state in self.states.values_mut() {
            if state.is_flicked && state.phase == ScrollPhase::Active {
                let is_fast = state.velocity_x.hypot(state.velocity_y) > VELOCITY_THRESHOLD;
                state.momentum_active = is_fast;
                state.phase = match is_fast {
                    true => ScrollPhase::Momentum,
                    false => ScrollPhase::Idle,
                };
            }
        }
    }

    /// Whether it still scrolls by itself
    pub fn is_moving(&self, entity: Entity) -> bool {
        let state = self.states.get(&entity);
        state.is_some_and(|s| s.phase == ScrollPhase::Momentum)
    }

    /// What an event of a touchpad is. Nobody knows if the platform doesn't say when fingers are gone.
    pub fn phase_of(&self, delta: (f64, f64)) -> Option<FingerPhase> {
        if self.finger.is_some() {
            return self.finger;
        }
        if !self.phase_reliable {
            return None;
        }
        match self.gesture {
            GesturePhase::Touching => Some(FingerPhase::Move),
            GesturePhase::NativeMomentum => Some(FingerPhase::Momentum),
            GesturePhase::Released | GesturePhase::Idle if delta == (0.0, 0.0) => {
                Some(FingerPhase::End)
            }
            // The last step can be in the same frame as the end.
            GesturePhase::Released => Some(FingerPhase::Move),
            GesturePhase::Idle => None,
        }
    }
}

/// What fingers on a touchpad do while something is scrolled, for those that scroll by themselves
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerPhase {
    Move,
    /// They are gone, and the system goes on.
    Momentum,
    /// They are gone, or the momentum is over.
    End,
}

impl FingerPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Momentum => "momentum",
            Self::End => "end",
        }
    }
}

/// A synthetic scroll event to be dispatched through the BYO event system.
pub struct SyntheticScroll {
    pub entity: Entity,
    pub delta_x: f64,
    pub delta_y: f64,
    pub content_width: f64,
    pub content_height: f64,
    pub viewport_width: f64,
    pub viewport_height: f64,
    /// Clamped scroll position.
    pub scroll: (f64, f64),
    /// How far past the bounds it is.
    pub overflow: (f64, f64),
}

/// What a touchpad says, where the system tells fingers from momentum
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum TouchpadStep {
    /// Fingers are on it, even if they don't move.
    Down,
    Up,
    /// The system scrolls on by itself, or no longer does.
    Momentum(bool),
}

/// Per-entity overscroll visual offset (applied as [`Ends`] say).
pub struct OverscrollUpdate {
    pub entity: Entity,
    pub offset_x: f64,
    pub offset_y: f64,
}

/// Per-entity clamped scroll position to write to Bevy's ScrollPosition.
pub struct ScrollPositionUpdate {
    pub entity: Entity,
    pub x: f64,
    pub y: f64,
}

/// Duration of inactivity (seconds) before transitioning from Active → Momentum.
const MOMENTUM_GAP_SECS: f64 = 0.05;

/// How long fingers have to rest until what they did before no longer counts (seconds)
const REST_SECS: f64 = 0.1;

/// Velocity threshold below which momentum stops (px/s).
pub const VELOCITY_THRESHOLD: f64 = 10.0;

/// Per-frame velocity decay exponent (applied as `velocity *= DECAY^(dt*60)`).
/// 0.92 at 60fps means ~8% decay per frame — snappier stop than 0.95.
const MOMENTUM_DECAY: f64 = 0.92;

/// The same after a finger on the screen, which one expects to push things further than two on a touchpad
pub const FLICK_DECAY: f64 = 0.967;

/// Velocity smoothing factor for incoming events (exponential moving average).
/// Lower = smoother velocity estimates, higher = more responsive.
const VELOCITY_SMOOTHING: f64 = 0.3;

/// Maximum time gap (seconds) between events before velocity is reset.
/// If more than this time has passed since the last scroll event, the
/// previous velocity is discarded (it's stale and irrelevant).
const STALE_EVENT_THRESHOLD: f64 = 1.0;

/// Overscroll damping constant for logarithmic resistance (pixels).
/// Controls how quickly resistance builds up. Higher = more forgiving pull.
/// `visual_offset = DAMPING * ln(1 + |overflow| / DAMPING)` — at small deltas
/// the response is nearly 1:1, at large accumulated overflow it asymptotes.
const OVERSCROLL_DAMPING: f64 = 200.0;

/// Spring constant for overscroll snapback (higher = faster return).
/// Only active after the user releases (Momentum/Idle phases).
const OVERSCROLL_SPRING: f64 = 12.0;

/// Overscroll offset below which we snap to zero (avoids endless springback).
const OVERSCROLL_SNAP_THRESHOLD: f64 = 0.5;

/// Input resistance factor for overscroll (pixels). When the user is scrolling
/// past bounds, each additional pixel of input produces less and less actual
/// movement: `effective = delta / (1 + |overflow| / RESISTANCE)`. At 0px
/// overflow the ratio is 1:1; at RESISTANCE px overflow it's 50%.
const OVERSCROLL_RESISTANCE: f64 = 100.0;

impl ScrollPhysics {
    /// Fingers that are put down hold what still moves.
    fn stop_momentum(&mut self) {
        for state in self.states.values_mut() {
            if state.phase != ScrollPhase::Active {
                state.phase = ScrollPhase::Active;
                state.momentum_active = false;
                state.velocity_x = 0.0;
                state.velocity_y = 0.0;
            }
        }
    }

    pub fn on_touchpad(&mut self, step: TouchpadStep) {
        match step {
            TouchpadStep::Down => self.has_lifted = false,
            TouchpadStep::Up => self.has_lifted = self.gesture == GesturePhase::Touching,
            TouchpadStep::Momentum(_) => {}
        }
        self.gesture = match (step, self.gesture) {
            (TouchpadStep::Down, GesturePhase::Touching) => return,
            (TouchpadStep::Down, _) => {
                self.stop_momentum();
                GesturePhase::Touching
            }
            (TouchpadStep::Up, _) => GesturePhase::Released,
            // That of before can end after fingers are there again.
            (TouchpadStep::Momentum(_), GesturePhase::Touching) => return,
            (TouchpadStep::Momentum(true), _) => GesturePhase::NativeMomentum,
            (TouchpadStep::Momentum(false), _) => GesturePhase::Idle,
        };
    }

    /// Handle a winit `TouchPhase::Started` event.
    pub fn on_gesture_started(&mut self) {
        // Only macOS has momentum of its own, and that comes in another way. So these are fingers,
        // also while what they did before still glides.
        if self.phase_reliable && self.gesture != GesturePhase::Touching {
            self.stop_momentum();
        }
        self.gesture = GesturePhase::Touching;
    }

    /// Handle a winit `TouchPhase::Moved` event.
    pub fn on_gesture_moved(&mut self) {
        // Moved doesn't change state — just confirms we're still in the
        // current phase (Touching or NativeMomentum).
    }

    /// Handle a winit `TouchPhase::Ended` or `Cancelled` event.
    pub fn on_gesture_ended(&mut self) {
        if !self.phase_reliable {
            // First completed cycle proves the platform delivers phases.
            self.phase_reliable = true;
        }
        self.gesture = match self.gesture {
            GesturePhase::Touching => GesturePhase::Released,
            GesturePhase::NativeMomentum => GesturePhase::Idle,
            other => other,
        };
    }

    /// Get the current clamped scroll position for an entity.
    pub fn clamped_position(&self, entity: Entity) -> (f64, f64) {
        self.states
            .get(&entity)
            .map(|s| (s.clamped_x(), s.clamped_y()))
            .unwrap_or((0.0, 0.0))
    }

    /// Get the current overscroll overflow for an entity.
    pub fn overflow(&self, entity: Entity) -> (f64, f64) {
        self.states
            .get(&entity)
            .map(|s| (s.overflow_x(), s.overflow_y()))
            .unwrap_or((0.0, 0.0))
    }

    /// It begins at the right, so it is scrolled further if what is in it moves to the right. [`Self::on_raw_scroll`]
    /// gets how far it is scrolled then, and not how far it moves.
    pub fn set_rtl(&mut self, entity: Entity, is_rtl: bool) {
        if let Some(state) = self.states.get_mut(&entity) {
            state.is_rtl = is_rtl;
        }
    }

    /// Forget what an entity was doing, because it was put somewhere else.
    pub fn stop(&mut self, entity: Entity) {
        self.states.remove(&entity);
    }

    /// What is being scrolled, or moves by itself
    pub fn active(&self) -> Vec<Entity> {
        self.states.keys().copied().collect()
    }

    /// Override physics state from controlled scroll props.
    /// Kills momentum and sets position to match the prop value on each axis.
    pub fn apply_controlled(&mut self, entity: Entity, sx: Option<f32>, sy: Option<f32>) {
        if let Some(state) = self.states.get_mut(&entity) {
            if let Some(sx) = sx {
                state.scroll_x = (sx as f64).clamp(0.0, state.max_x());
                state.velocity_x = 0.0;
            }
            if let Some(sy) = sy {
                state.scroll_y = (sy as f64).clamp(0.0, state.max_y());
                state.velocity_y = 0.0;
            }
        }
    }

    /// Record a raw scroll event from the compositor observer.
    #[allow(clippy::too_many_arguments)]
    pub fn on_raw_scroll(
        &mut self,
        entity: Entity,
        delta_x: f64,
        delta_y: f64,
        time: f64,
        content_width: f64,
        content_height: f64,
        viewport_width: f64,
        viewport_height: f64,
        cur_scroll_x: f64,
        cur_scroll_y: f64,
        scroll_x_enabled: bool,
        scroll_y_enabled: bool,
    ) {
        // That would only make it look slower.
        if self.finger == Some(FingerPhase::End) {
            return;
        }

        // Zero out deltas on disabled axes
        let delta_x = if scroll_x_enabled { delta_x } else { 0.0 };
        let delta_y = if scroll_y_enabled { delta_y } else { 0.0 };

        // If both axes are disabled, nothing to do
        if delta_x == 0.0 && delta_y == 0.0 && !self.states.contains_key(&entity) {
            return;
        }

        let is_new = !self.states.contains_key(&entity);
        let state = self.states.entry(entity).or_default();

        // Store axis configuration
        state.scroll_x_enabled = scroll_x_enabled;
        state.scroll_y_enabled = scroll_y_enabled;

        // Update dimensions first — needed for max_x/max_y clamping below.
        state.content_width = content_width;
        state.content_height = content_height;
        state.viewport_width = viewport_width;
        state.viewport_height = viewport_height;

        // Initialize scroll position from Bevy's actual value when state is
        // freshly created, so overscroll detection works correctly at any
        // scroll offset (not just the top). Clamp to valid range to avoid
        // massive overscroll if controlled scroll-y was set to a huge value
        // (e.g. 999999 to mean "scroll to bottom").
        if is_new {
            state.scroll_x = cur_scroll_x.clamp(0.0, state.max_x());
            state.scroll_y = cur_scroll_y.clamp(0.0, state.max_y());
        }

        // Cancel any active momentum — user re-engaged
        if state.phase == ScrollPhase::Momentum {
            state.momentum_active = false;
            // A finger holds it.
            if self.finger.is_some() {
                state.velocity_x = 0.0;
                state.velocity_y = 0.0;
            }
        }
        state.is_flicked = self.finger.is_some();

        let dt = time - state.last_event_time;
        let is_stale = dt > STALE_EVENT_THRESHOLD;

        if is_stale {
            state.velocity_x = 0.0;
            state.velocity_y = 0.0;
        }

        let dt = dt.max(1.0 / 240.0);
        let instant_vx = delta_x / dt;
        let instant_vy = delta_y / dt;

        if is_stale {
            state.velocity_x = instant_vx;
            state.velocity_y = instant_vy;
        } else {
            state.velocity_x =
                state.velocity_x * (1.0 - VELOCITY_SMOOTHING) + instant_vx * VELOCITY_SMOOTHING;
            state.velocity_y =
                state.velocity_y * (1.0 - VELOCITY_SMOOTHING) + instant_vy * VELOCITY_SMOOTHING;
        }

        state.last_event_time = time;
        state.phase = ScrollPhase::Active;

        // Apply overscroll resistance: dampen deltas when past bounds.
        // Only dampen the component pushing *further* past bounds.
        let effective_dx = dampen_overscroll_delta(delta_x, state.overflow_x());
        let effective_dy = dampen_overscroll_delta(delta_y, state.overflow_y());

        // Unclamped scroll — overscroll is just scroll going past [0, max].
        // Negate: Bevy delta_y < 0 = scroll down, but ScrollPosition increases downward.
        state.scroll_x -= effective_dx;
        state.scroll_y -= effective_dy;
        if self.ends == Ends::None {
            state.hold();
        }
    }

    /// Tick the scroll physics for all entities. Returns synthetic scroll events
    /// that should be dispatched through the BYO event system.
    pub fn tick(&mut self, time: f64, dt: f64) -> Vec<SyntheticScroll> {
        let mut events = Vec::new();
        let mut to_remove = Vec::new();
        let touch_held = self.touch_held();
        let has_hard_ends = self.ends == Ends::None;

        for (&entity, state) in &mut self.states {
            let before = (state.scroll_x, state.scroll_y);
            let mut momentum = (0.0, 0.0);
            match state.phase {
                ScrollPhase::Active => {
                    // No spring during Active — overscroll accumulates freely
                    // while the user is pulling.
                    let gap = time - state.last_event_time;
                    if touch_held && gap > REST_SECS {
                        state.velocity_x = 0.0;
                        state.velocity_y = 0.0;
                    }
                    // Don't transition out of Active while the user's finger
                    // is on the trackpad — the gap is just a pause in gesture,
                    // not a release.
                    if gap > MOMENTUM_GAP_SECS && !touch_held {
                        if gap > STALE_EVENT_THRESHOLD {
                            state.phase = ScrollPhase::Idle;
                            state.velocity_x = 0.0;
                            state.velocity_y = 0.0;
                            if !state.has_overflow() {
                                to_remove.push(entity);
                            }
                        } else {
                            let speed = (state.velocity_x * state.velocity_x
                                + state.velocity_y * state.velocity_y)
                                .sqrt();
                            if speed > VELOCITY_THRESHOLD {
                                state.phase = ScrollPhase::Momentum;
                                state.momentum_active = true;
                            } else {
                                state.phase = ScrollPhase::Idle;
                                state.velocity_x = 0.0;
                                state.velocity_y = 0.0;
                                if !state.has_overflow() {
                                    to_remove.push(entity);
                                }
                            }
                        }
                    }
                }
                ScrollPhase::Momentum => {
                    let decay = match state.is_flicked {
                        true => FLICK_DECAY,
                        false => MOMENTUM_DECAY,
                    };
                    let decay = decay.powf(dt * 60.0);
                    state.velocity_x *= decay;
                    state.velocity_y *= decay;

                    // Enforce axis locking on momentum velocity
                    if !state.scroll_x_enabled {
                        state.velocity_x = 0.0;
                    }
                    if !state.scroll_y_enabled {
                        state.velocity_y = 0.0;
                    }

                    let speed = (state.velocity_x * state.velocity_x
                        + state.velocity_y * state.velocity_y)
                        .sqrt();

                    if speed < VELOCITY_THRESHOLD {
                        state.phase = ScrollPhase::Idle;
                        state.momentum_active = false;
                        state.velocity_x = 0.0;
                        state.velocity_y = 0.0;
                        if !state.has_overflow() {
                            to_remove.push(entity);
                        }
                    } else {
                        let delta_x = state.velocity_x * dt;
                        let delta_y = state.velocity_y * dt;
                        // Apply momentum delta (negated, same convention as on_raw_scroll)
                        state.scroll_x -= delta_x;
                        state.scroll_y -= delta_y;
                        momentum = (delta_x, delta_y);
                    }
                    if has_hard_ends {
                        state.hold();
                    }

                    // Spring scroll back toward [0, max] after release
                    spring_toward_bounds(state, dt);
                }
                ScrollPhase::Idle => {
                    // Spring scroll back toward [0, max]
                    spring_toward_bounds(state, dt);

                    if !state.has_overflow() {
                        // Snap exactly to bounds
                        state.scroll_x = state.clamped_x();
                        state.scroll_y = state.clamped_y();
                        to_remove.push(entity);
                    }
                }
            }

            // Also while it springs back, or others would keep the overscroll.
            if before != (state.scroll_x, state.scroll_y) {
                events.push(SyntheticScroll {
                    entity,
                    delta_x: state.turned(momentum.0),
                    delta_y: momentum.1,
                    content_width: state.content_width,
                    content_height: state.content_height,
                    viewport_width: state.viewport_width,
                    viewport_height: state.viewport_height,
                    scroll: (state.clamped_x(), state.clamped_y()),
                    overflow: (state.overflow_x(), state.overflow_y()),
                });
            }
        }

        for entity in to_remove {
            self.states.remove(&entity);
        }

        // When all scroll states are cleaned up, reset Released gesture to
        // Idle. The Released state waits for native momentum (Started), but
        // if our own synthetic momentum ran to completion instead, there's
        // nothing left to track.
        if self.states.is_empty() && self.gesture == GesturePhase::Released {
            self.gesture = GesturePhase::Idle;
        }

        events
    }

    /// Get the clamped scroll positions to write to Bevy's ScrollPosition.
    pub fn scroll_position_updates(&self) -> Vec<ScrollPositionUpdate> {
        self.states
            .iter()
            .map(|(&entity, s)| ScrollPositionUpdate {
                entity,
                x: s.clamped_x(),
                y: s.clamped_y(),
            })
            .collect()
    }

    /// Get the current visual overscroll offsets for all active entities.
    /// Converts overflow to visual offset via logarithmic damping.
    /// Always returns all entities in physics.states so that OverscrollState
    /// is kept in sync — even when overflow is near zero, we must write (0,0)
    /// to clear any previous non-zero offset.
    pub fn overscroll_updates(&self) -> Vec<OverscrollUpdate> {
        self.states
            .iter()
            .map(|(&entity, s)| OverscrollUpdate {
                entity,
                // Negate: overflow < 0 (past top) → translate content DOWN (positive)
                offset_x: s.turned(-rubber_band(s.overflow_x())),
                offset_y: -rubber_band(s.overflow_y()),
            })
            .collect()
    }
}

/// Dampen a scroll delta when already in overscroll. If the delta would push
/// *further* past bounds, it's reduced by `1 / (1 + |overflow| / RESISTANCE)`.
/// If the delta is pulling *back* toward bounds (reducing overflow), it passes
/// through unmodified so the user can easily return.
fn dampen_overscroll_delta(delta: f64, overflow: f64) -> f64 {
    if overflow.abs() < 0.01 {
        return delta;
    }
    // Delta is negated before applying to scroll: `scroll -= delta`.
    // So `delta > 0` means scroll decreases (scroll up), `delta < 0` means scroll increases (scroll down).
    // Overflow < 0 = past top, overflow > 0 = past bottom.
    // "Pushing further" = overflow < 0 && delta > 0 (scrolling up past top)
    //                    = overflow > 0 && delta < 0 (scrolling down past bottom)
    let pushing_further = (overflow < 0.0 && delta > 0.0) || (overflow > 0.0 && delta < 0.0);
    if pushing_further {
        delta / (1.0 + overflow.abs() / OVERSCROLL_RESISTANCE)
    } else {
        delta
    }
}

/// Logarithmic rubberband: converts raw overflow (px) to visual offset (px).
/// At small overflows the response is nearly 1:1; at large overflows it
/// asymptotes toward `OVERSCROLL_DAMPING`. Sign is preserved.
pub(crate) fn rubber_band(overflow: f64) -> f64 {
    if overflow.abs() < 0.01 {
        return 0.0;
    }
    let sign = overflow.signum();
    sign * OVERSCROLL_DAMPING * (1.0 + overflow.abs() / OVERSCROLL_DAMPING).ln()
}

/// Spring `scroll_x/y` back toward `[0, max]` bounds (exponential decay of overflow).
fn spring_toward_bounds(state: &mut EntityScrollState, dt: f64) {
    let factor = (-OVERSCROLL_SPRING * dt).exp();

    let overflow_x = state.overflow_x();
    if overflow_x.abs() > OVERSCROLL_SNAP_THRESHOLD {
        // Decay the overflow portion, keep the clamped portion
        state.scroll_x = state.clamped_x() + overflow_x * factor;
    } else if overflow_x.abs() > 0.0 {
        // Snap to bounds
        state.scroll_x = state.clamped_x();
    }

    let overflow_y = state.overflow_y();
    if overflow_y.abs() > OVERSCROLL_SNAP_THRESHOLD {
        state.scroll_y = state.clamped_y() + overflow_y * factor;
    } else if overflow_y.abs() > 0.0 {
        state.scroll_y = state.clamped_y();
    }
}

// ---------------------------------------------------------------------------
// Bevy system: tick scroll physics and dispatch synthetic events
// ---------------------------------------------------------------------------

use crate::events::engine::{EngineHandle, EngineInput, PointerData, PointerEvent, SpineNode};
use crate::events::observers::{Scrolling, compute_element_size};
use crate::id_map::IdMap;
use crate::style::theme::{self, AppearanceProps, Made};
use bevy::input::{mouse::MouseWheel, touch::TouchPhase};
use bevy::ui::{
    BackgroundGradient, ColorStop, IgnoreScroll, RadialGradient, RadialGradientShape,
    ScrollPosition, UiPosition,
};
use bevy::window::RequestRedraw;
use byo::protocol::EventKind;

/// ECS component that tracks the current overscroll visual offset for an entity.
/// What is done with it depends on [`Ends`].
#[derive(Component, Debug, Default)]
#[component(storage = "SparseSet")]
pub struct OverscrollState {
    pub offset_x: f32,
    pub offset_y: f32,
    /// When true, this overscroll was set by an external source (tap sync)
    /// and should not be cleared by tick_scroll_physics.
    pub external: bool,
}

/// The `appearance` says what happens at the ends.
pub fn update_overscroll(
    appearances: Query<(&AppearanceProps, &Made)>,
    mut physics: ResMut<ScrollPhysics>,
) {
    let last = appearances.iter().max_by_key(|(_, made)| made.0);
    let ends = last.map_or(Ends::default(), |(props, _)| {
        Ends::new(props.overscroll.as_deref(), props.reduced_motion)
    });
    if physics.ends != ends {
        physics.ends = ends;
    }
}

/// The light at an edge of what is scrolled, in which it is
#[derive(Component)]
pub struct Glow {
    of: Entity,
    is_sideways: bool,
}

/// How far the light reaches at most, in logical pixels
const GLOW_DEPTH: f32 = 90.0;

/// How strong it is at most
const GLOW_ALPHA: f32 = 0.22;

/// What one has to pull for all of it, in logical pixels
const GLOW_FULL: f32 = 110.0;

/// The place and the picture of a light. `offset` is above 0 at the top and at the left.
fn glow(offset: f32, is_sideways: bool, color: Color, is_calm: bool) -> (Node, BackgroundGradient) {
    let far = (offset.abs() / GLOW_FULL).min(1.0);
    // Without motion, it only fades.
    let depth = Val::Percent(if is_calm { 100.0 } else { 30.0 + 70.0 * far });
    // It ends at the corners, as something else can be next to it there.
    let (whole, half) = (Val::Percent(100.0), Val::Percent(50.0));
    let is_first = offset > 0.0;
    let mut node = Node {
        position_type: PositionType::Absolute,
        ..default()
    };
    let (at, shape) = if is_sideways {
        (node.top, node.height, node.width) = (Val::ZERO, whole, Val::Px(GLOW_DEPTH));
        match is_first {
            true => node.left = Val::ZERO,
            false => node.right = Val::ZERO,
        }
        let at = if is_first {
            UiPosition::LEFT
        } else {
            UiPosition::RIGHT
        };
        (at, RadialGradientShape::Ellipse(depth, half))
    } else {
        (node.left, node.width, node.height) = (Val::ZERO, whole, Val::Px(GLOW_DEPTH));
        match is_first {
            true => node.top = Val::ZERO,
            false => node.bottom = Val::ZERO,
        }
        let at = if is_first {
            UiPosition::TOP
        } else {
            UiPosition::BOTTOM
        };
        (at, RadialGradientShape::Ellipse(half, depth))
    };
    let light = |part: f32| color.with_alpha(GLOW_ALPHA * far * part);
    let stops = vec![
        ColorStop::percent(light(1.0), 0.0),
        ColorStop::percent(light(0.5), 55.0),
        ColorStop::percent(light(0.0), 100.0),
    ];
    (node, RadialGradient::new(at, shape, stops).into())
}

/// Lights are only there while something is pulled.
pub fn draw_glows(
    mut commands: Commands,
    physics: Res<ScrollPhysics>,
    pulled: Query<(Entity, &OverscrollState)>,
    views: Query<&crate::props::view::ViewProps>,
    mut glows: Query<(Entity, &Glow, &mut Node, &mut BackgroundGradient)>,
) {
    if glows.is_empty() && (physics.ends != Ends::Glow || pulled.is_empty()) {
        return;
    }
    let look = |of, offset, is_sideways| {
        let around = views.get(of).map(|v| v.around).unwrap_or_default();
        let _within = theme::within(around);
        let theme = theme::current();
        let color = theme.color("accent").unwrap_or(Color::WHITE);
        glow(offset, is_sideways, color, theme.has_reduced_motion)
    };
    let offset = |state: &OverscrollState, is_sideways: bool| match is_sideways {
        _ if physics.ends != Ends::Glow => 0.0,
        true => state.offset_x,
        false => state.offset_y,
    };
    let mut there = Vec::new();
    for (entity, glow, mut node, mut gradient) in &mut glows {
        let state = pulled.get(glow.of);
        let offset = state.map_or(0.0, |(_, state)| offset(state, glow.is_sideways));
        if offset == 0.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        there.push((glow.of, glow.is_sideways));
        let (new_node, new_gradient) = look(glow.of, offset, glow.is_sideways);
        node.set_if_neq(new_node);
        gradient.set_if_neq(new_gradient);
    }
    for (of, state) in &pulled {
        for is_sideways in [false, true] {
            let offset = offset(state, is_sideways);
            if offset == 0.0 || there.contains(&(of, is_sideways)) {
                continue;
            }
            commands.spawn((
                Glow { of, is_sideways },
                look(of, offset, is_sideways),
                // It stays at the edge, above everything else, and nobody can press it.
                IgnoreScroll(BVec2::TRUE),
                ZIndex(i32::MAX),
                Pickable::IGNORE,
                ChildOf(of),
            ));
        }
    }
}

/// System that ticks scroll physics each frame and dispatches synthetic
/// momentum scroll events through the propagation engine.
///
/// During active momentum, writes `RequestRedraw` to keep Bevy's reactive
/// loop updating.
#[allow(clippy::too_many_arguments)]
pub fn tick_scroll_physics(
    mut commands: Commands,
    mut physics: ResMut<ScrollPhysics>,
    time: Res<Time>,
    engine: Res<EngineHandle>,
    id_map: Res<IdMap>,
    node_query: Query<&ComputedNode>,
    scrolling: Scrolling,
    parent_query: Query<&ChildOf>,
    scroll_query: Query<(Entity, &ScrollPosition), With<Node>>,
    mut overscroll_query: Query<(Entity, &mut OverscrollState)>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let now = time.elapsed_secs_f64();
    let dt = time.delta_secs_f64();

    if dt <= 0.0 {
        return;
    }

    // Forget what was removed while it was still moving.
    physics
        .states
        .retain(|entity, _| scroll_query.contains(*entity));

    // No sync from Bevy — our scroll_x/y is the source of truth.
    let synthetic_events = physics.tick(now, dt);

    // Keep Bevy's reactive loop updating while physics are active
    // (momentum decay, overscroll springback, etc.)
    if !physics.states.is_empty() {
        redraw.write(RequestRedraw);
    }

    // Apply overscroll offsets to ECS components
    for update in physics.overscroll_updates() {
        if let Ok((_, mut state)) = overscroll_query.get_mut(update.entity) {
            state.offset_x = update.offset_x as f32;
            state.offset_y = update.offset_y as f32;
            state.external = false;
        } else {
            commands.entity(update.entity).insert(OverscrollState {
                offset_x: update.offset_x as f32,
                offset_y: update.offset_y as f32,
                external: false,
            });
        }
    }

    // Clear overscroll on entities that no longer have active overscroll.
    // Skip externally-set overscroll (from tap sync — managed by scroll messages).
    for (entity, mut state) in &mut overscroll_query {
        if !state.external
            && (state.offset_x != 0.0 || state.offset_y != 0.0)
            && !physics.states.contains_key(&entity)
            && scroll_query.contains(entity)
        {
            state.offset_x = 0.0;
            state.offset_y = 0.0;
        }
    }

    for event in synthetic_events {
        // The event.entity is the viewport (has ScrollPosition).
        let Some(event_target) = scrolling.listener(event.entity, &parent_query) else {
            continue;
        };

        let Some(target_byo_id) = id_map.get_id(event_target) else {
            continue;
        };

        let (w, h) = compute_element_size(event_target, &node_query);

        // Read authoritative clamped position and overflow (compositor owns scroll state)
        let (scroll_x, scroll_y) = event.scroll;
        let (overflow_x, overflow_y) = event.overflow;

        let mut pointer = PointerData::mouse(0.0, 0.0, true);
        pointer.scroll_delta_x = event.delta_x;
        pointer.scroll_delta_y = event.delta_y;
        pointer.content_width = event.content_width;
        pointer.content_height = event.content_height;
        pointer.viewport_width = event.viewport_width;
        pointer.viewport_height = event.viewport_height;
        pointer.scroll_x = scroll_x;
        pointer.scroll_y = scroll_y;
        pointer.scroll_overflow_x = overflow_x;
        pointer.scroll_overflow_y = overflow_y;
        pointer.target = target_byo_id.to_string();
        pointer.target_width = w;
        pointer.target_height = h;

        let spine = vec![SpineNode::direct(target_byo_id.to_string(), 0.0, 0.0, w, h)];

        engine.send(EngineInput::Pointer(PointerEvent::new(
            EventKind::Scroll,
            pointer,
            spine,
        )));
    }
}

/// System that tracks the phase of scroll gestures.
///
/// On macOS, a trackpad scroll produces two TouchPhase cycles:
///   Started→Moved→Ended (user input) then Started→Moved→Ended (native momentum)
///
/// We track a state machine to:
/// 1. Know when the finger is held (suppress spring snapback)
/// 2. Detect native momentum (filter it out, use our own synthetic momentum)
pub fn track_scroll_touch_phase(
    mut events: MessageReader<MouseWheel>,
    mut physics: ResMut<ScrollPhysics>,
) {
    // winit has one phase for both, so momentum that ends looks like fingers that are gone.
    if cfg!(target_os = "macos") {
        events.clear();
        for step in crate::events::gesture::take_touchpad_steps() {
            physics.on_touchpad(step);
        }
        return;
    }
    for event in events.read() {
        match event.phase {
            TouchPhase::Started => physics.on_gesture_started(),
            TouchPhase::Moved => physics.on_gesture_moved(),
            TouchPhase::Ended | TouchPhase::Canceled => physics.on_gesture_ended(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_scroll_sets_active_phase() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        physics.on_raw_scroll(
            entity, 0.0, -20.0, 1.0, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
        );
        assert!(physics.states.contains_key(&entity));
        assert_eq!(physics.states[&entity].phase, ScrollPhase::Active);
    }

    #[test]
    fn hard_ends() {
        let mut physics = ScrollPhysics {
            ends: Ends::None,
            ..ScrollPhysics::default()
        };
        let entity = Entity::from_bits(1);
        for i in 0..5 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, 20.0, t, 0.0, 1000.0, 0.0, 500.0, 0.0, 30.0, true, true,
            );
            assert_eq!(physics.overflow(entity), (0.0, 0.0));
        }
        assert_eq!(physics.clamped_position(entity), (0.0, 0.0));
        // It can still go on by itself, but only up to the end.
        for i in 0..10 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, -48.0, t, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
            );
        }
        let mut time = 1.2;
        for _ in 0..200 {
            time += 0.016;
            for event in physics.tick(time, 0.016) {
                assert_eq!(event.overflow, (0.0, 0.0));
                assert!(event.scroll.1 <= 500.0);
            }
        }
        assert!(!physics.active().contains(&entity));
    }

    #[test]
    fn what_someone_wants_at_the_ends() {
        assert_eq!(Ends::new(None, false), Ends::Bounce);
        assert_eq!(Ends::new(Some("on"), false), Ends::Bounce);
        assert_eq!(Ends::new(Some("stretch"), false), Ends::Stretch);
        assert_eq!(Ends::new(Some("glow"), false), Ends::Glow);
        assert_eq!(Ends::new(Some("off"), false), Ends::None);
        // Nothing moves then, but there can be a light.
        assert_eq!(Ends::new(None, true), Ends::None);
        assert_eq!(Ends::new(Some("stretch"), true), Ends::None);
        assert_eq!(Ends::new(Some("glow"), true), Ends::Glow);
    }

    #[test]
    fn what_is_stretched_stays_at_its_edge() {
        for offset in [60.0_f32, -60.0, 4000.0] {
            let (moved, scale) = Ends::Stretch.place(offset, 400.0);
            assert!(scale > 1.0 && scale <= 1.0 + MOST_STRETCHED, "{scale}");
            // Where the edge is now, seen from the center
            let edge = -200.0 * offset.signum();
            assert!((edge * scale + moved - edge).abs() < 0.01, "{offset}");
        }
        assert_eq!(Ends::Stretch.place(0.0, 400.0).1, 1.0);
        assert_eq!(Ends::Stretch.place(50.0, 0.0), (0.0, 1.0));
        assert_eq!(Ends::Bounce.place(50.0, 400.0), (50.0, 1.0));
        assert_eq!(Ends::Glow.place(50.0, 400.0), (0.0, 1.0));
    }

    #[test]
    fn lights_are_at_the_edge_that_is_pulled() {
        let (top, weak) = glow(20.0, false, Color::WHITE, false);
        assert_eq!((top.top, top.bottom), (Val::ZERO, Val::Auto));
        let (bottom, strong) = glow(-90.0, false, Color::WHITE, false);
        assert_eq!((bottom.top, bottom.bottom), (Val::Auto, Val::ZERO));
        assert_ne!(weak, strong);
        let (right, _) = glow(-20.0, true, Color::WHITE, false);
        assert_eq!((right.left, right.right), (Val::Auto, Val::ZERO));
        assert_eq!(right.height, Val::Percent(100.0));
    }

    #[test]
    fn phases_for_others() {
        let mut physics = ScrollPhysics {
            phase_reliable: false,
            ..ScrollPhysics::default()
        };
        let (some, none) = ((0.0, 5.0), (0.0, 0.0));
        physics.gesture = GesturePhase::Touching;
        assert_eq!(physics.phase_of(some), None);
        physics.phase_reliable = true;
        assert_eq!(physics.phase_of(some), Some(FingerPhase::Move));
        physics.on_touchpad(TouchpadStep::Up);
        assert_eq!(physics.phase_of(some), Some(FingerPhase::Move));
        assert_eq!(physics.phase_of(none), Some(FingerPhase::End));
        physics.on_touchpad(TouchpadStep::Momentum(true));
        assert_eq!(physics.phase_of(some), Some(FingerPhase::Momentum));
        physics.on_touchpad(TouchpadStep::Momentum(false));
        assert_eq!(physics.phase_of(none), Some(FingerPhase::End));
        // Something without fingers
        assert_eq!(physics.phase_of(some), None);
    }

    #[test]
    fn fingers_that_leave_are_heard_of() {
        let mut physics = ScrollPhysics {
            phase_reliable: true,
            ..ScrollPhysics::default()
        };
        // All of it in one frame, as when someone flicks something away
        for step in [
            TouchpadStep::Down,
            TouchpadStep::Up,
            TouchpadStep::Momentum(true),
        ] {
            physics.on_touchpad(step);
        }
        assert!(!physics.take_lift((9.0, 0.0)));
        assert!(physics.take_lift((0.0, 0.0)));
        assert!(!physics.take_lift((0.0, 0.0)));
        // Those who put their fingers down again don't want that any more.
        physics.on_touchpad(TouchpadStep::Down);
        physics.on_touchpad(TouchpadStep::Up);
        physics.on_touchpad(TouchpadStep::Down);
        assert!(!physics.take_lift((0.0, 0.0)));
    }

    #[test]
    fn fingers_hold_what_moves() {
        let entity = Entity::from_bits(1);
        let flick = |physics: &mut ScrollPhysics| {
            physics.on_touchpad(TouchpadStep::Down);
            for i in 0..5 {
                let t = 1.0 + f64::from(i) * 0.016;
                physics.on_raw_scroll(
                    entity, 0.0, -20.0, t, 0.0, 9000.0, 0.0, 500.0, 0.0, 0.0, true, true,
                );
            }
        };
        let mut physics = ScrollPhysics {
            phase_reliable: true,
            ..ScrollPhysics::default()
        };
        flick(&mut physics);
        physics.on_touchpad(TouchpadStep::Up);
        physics.on_touchpad(TouchpadStep::Momentum(true));
        physics.tick(1.13, 0.016);
        assert!(!physics.tick(1.146, 0.016).is_empty());
        // The end of the momentum comes after the fingers.
        physics.on_touchpad(TouchpadStep::Down);
        physics.on_touchpad(TouchpadStep::Momentum(false));
        assert!(physics.tick(1.162, 0.016).is_empty());
        physics.on_touchpad(TouchpadStep::Up);
        for i in 0..20 {
            assert!(physics.tick(1.3 + f64::from(i) * 0.016, 0.016).is_empty());
        }

        // Nor does it go on if they have rested before they leave.
        flick(&mut physics);
        physics.tick(1.3, 0.016);
        physics.on_touchpad(TouchpadStep::Up);
        for i in 0..20 {
            assert!(physics.tick(1.32 + f64::from(i) * 0.016, 0.016).is_empty());
        }
    }

    #[test]
    fn momentum_starts_after_gap() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        // Send a burst of scroll events to build velocity
        for i in 0..5 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, -20.0, t, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
            );
        }
        // Tick after the gap
        let events = physics.tick(1.0 + 5.0 * 0.016 + MOMENTUM_GAP_SECS + 0.01, 0.016);
        // Should have transitioned to Momentum
        assert_eq!(physics.states[&entity].phase, ScrollPhase::Momentum);
        // No events yet on the tick that starts momentum; events come next tick
        // (the phase transition happened, next tick will produce synthetic events)
        let _ = events;
    }

    #[test]
    fn momentum_produces_synthetic_events() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        for i in 0..5 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, -30.0, t, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
            );
        }
        let base_time = 1.0 + 5.0 * 0.016;
        // Trigger Active → Momentum transition
        physics.tick(base_time + MOMENTUM_GAP_SECS + 0.01, 0.016);
        // Now tick during momentum
        let events = physics.tick(base_time + MOMENTUM_GAP_SECS + 0.026, 0.016);
        assert!(!events.is_empty(), "should produce synthetic scroll events");
        assert!(events[0].delta_y.abs() > 0.0);
    }

    #[test]
    fn new_raw_event_cancels_momentum() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        for i in 0..5 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, -30.0, t, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
            );
        }
        let base_time = 1.0 + 5.0 * 0.016;
        physics.tick(base_time + MOMENTUM_GAP_SECS + 0.01, 0.016);
        assert_eq!(physics.states[&entity].phase, ScrollPhase::Momentum);

        // New raw event arrives — should cancel momentum
        physics.on_raw_scroll(
            entity,
            0.0,
            -10.0,
            base_time + 0.1,
            0.0,
            1000.0,
            0.0,
            500.0,
            0.0,
            0.0,
            true,
            true,
        );
        assert_eq!(physics.states[&entity].phase, ScrollPhase::Active);
    }

    #[test]
    fn momentum_eventually_stops() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        physics.on_raw_scroll(
            entity, 0.0, -5.0, 1.0, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
        );
        let base_time = 1.0;
        // Trigger momentum
        physics.tick(base_time + MOMENTUM_GAP_SECS + 0.01, 0.016);
        // Tick many frames
        let mut t = base_time + 0.1;
        for _ in 0..500 {
            physics.tick(t, 0.016);
            t += 0.016;
        }
        // Should have cleaned up
        assert!(physics.states.is_empty());
    }

    #[test]
    fn momentum_starts_after_the_last_event() {
        let has_momentum = |physics: &ScrollPhysics| {
            let mut states = physics.states.values();
            states.any(|s| s.phase == ScrollPhase::Momentum)
        };
        let mut physics = ScrollPhysics::default();
        assert!(!has_momentum(&physics));

        let entity = Entity::from_bits(1);
        // Scroll down (negative delta → scroll_y increases, within bounds of large content)
        for i in 0..5 {
            let t = 1.0 + i as f64 * 0.016;
            physics.on_raw_scroll(
                entity, 0.0, -30.0, t, 0.0, 10000.0, 0.0, 500.0, 0.0, 0.0, true, true,
            );
        }
        assert!(!has_momentum(&physics)); // still Active, not Momentum

        let base_time = 1.0 + 5.0 * 0.016;
        physics.tick(base_time + MOMENTUM_GAP_SECS + 0.01, 0.016);
        assert!(has_momentum(&physics));
    }

    #[test]
    fn overscroll_accumulates_at_bounds() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        // Scroll up (positive delta) at top → scroll_y = 0 - 20 = -20
        // clamped = 0, overflow = -20
        physics.on_raw_scroll(
            entity, 0.0, 20.0, 1.0, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
        );
        let state = &physics.states[&entity];
        assert_eq!(state.scroll_y, -20.0); // unclamped, past min
        assert_eq!(state.clamped_y(), 0.0);
        assert_eq!(state.overflow_y(), -20.0);
    }

    #[test]
    fn overscroll_springs_back() {
        let mut physics = ScrollPhysics::default();
        let entity = Entity::from_bits(1);
        // Scroll up (positive delta) at top → scroll_y = 0 - 50 = -50
        physics.on_raw_scroll(
            entity, 0.0, 50.0, 1.0, 0.0, 1000.0, 0.0, 500.0, 0.0, 0.0, true, true,
        );
        let initial = physics.states[&entity].overflow_y();
        assert!(initial < 0.0);

        // Tick in idle until overscroll springs back
        physics.states.get_mut(&entity).unwrap().phase = ScrollPhase::Idle;
        let mut t = 1.1;
        for _ in 0..100 {
            physics.tick(t, 0.016);
            t += 0.016;
        }
        // Should have sprung back and been cleaned up
        assert!(physics.states.is_empty() || physics.states[&entity].overflow_y().abs() < 0.5);
    }

    #[test]
    fn a_second_flick_counts() {
        let mut physics = ScrollPhysics {
            phase_reliable: true,
            ..ScrollPhysics::default()
        };
        physics.on_gesture_started();
        physics.on_gesture_ended();
        assert!(physics.gesture == GesturePhase::Released);
        physics.on_gesture_started();
        assert!(physics.gesture == GesturePhase::Touching);
    }
}
