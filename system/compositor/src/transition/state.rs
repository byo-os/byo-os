//! Runtime animation state for active transitions.

use bevy::prelude::*;

use crate::props::types::{ByoShadow, shadow_list_approx_eq};

use super::config::{AnimatableProp, EaseFn, TransitionConfig, TransitionType, spring_step};

/// A value that can be interpolated during a transition.
#[derive(Debug, Clone)]
pub enum AnimatableValue {
    Val(Val),
    F32(f32),
    Color(Color),
    ShadowList(Vec<ByoShadow>),
}

impl AnimatableValue {
    /// Interpolate between two values at parameter `t` in [0, 1].
    pub fn interpolate(&self, to: &AnimatableValue, t: f32) -> AnimatableValue {
        match (self, to) {
            (AnimatableValue::F32(a), AnimatableValue::F32(b)) => {
                AnimatableValue::F32(a + (b - a) * t)
            }
            (AnimatableValue::Color(a), AnimatableValue::Color(b)) => {
                AnimatableValue::Color(lerp_color(*a, *b, t))
            }
            (AnimatableValue::Val(a), AnimatableValue::Val(b)) => {
                AnimatableValue::Val(lerp_val(*a, *b, t))
            }
            (AnimatableValue::ShadowList(a), AnimatableValue::ShadowList(b)) => {
                AnimatableValue::ShadowList(interpolate_shadow_lists(a, b, t))
            }
            // Mismatched types: snap to target
            _ => to.clone(),
        }
    }

    /// Extract f32 value, returning None for other types.
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            AnimatableValue::F32(v) => Some(*v),
            _ => None,
        }
    }

    #[cfg(test)]
    /// Extract Color value, returning None for other types.
    pub fn as_color(&self) -> Option<Color> {
        match self {
            AnimatableValue::Color(c) => Some(*c),
            _ => None,
        }
    }

    /// Extract Val value, returning None for other types.
    pub fn as_val(&self) -> Option<Val> {
        match self {
            AnimatableValue::Val(v) => Some(*v),
            _ => None,
        }
    }

    /// Extract the inner f32 from an F32 or any Val variant (except Auto).
    pub fn inner_f32(&self) -> Option<f32> {
        match self {
            AnimatableValue::F32(v) => Some(*v),
            AnimatableValue::Val(v) => match v {
                Val::Px(f)
                | Val::Percent(f)
                | Val::Vw(f)
                | Val::Vh(f)
                | Val::VMin(f)
                | Val::VMax(f)
                | Val::Em(f)
                | Val::Rem(f) => Some(*f),
                Val::Auto => None,
            },
            _ => None,
        }
    }

    /// If this is a length of 0, the same in the unit of another.
    fn zero_like(&self, other: &AnimatableValue) -> AnimatableValue {
        match (self, other) {
            (AnimatableValue::Val(a), AnimatableValue::Val(b))
                if *a != Val::Auto && *b != Val::Auto && self.inner_f32() == Some(0.0) =>
            {
                other.with_f32(0.0)
            }
            _ => self.clone(),
        }
    }

    /// Whether there is anything between two values. If not, properties change
    /// at once, as in CSS.
    fn can_reach(&self, to: &AnimatableValue) -> bool {
        match (self, to) {
            (AnimatableValue::Val(a), AnimatableValue::Val(b)) => {
                *a != Val::Auto && std::mem::discriminant(a) == std::mem::discriminant(b)
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(to),
        }
    }

    /// Whether two values look the same.
    fn approx_eq(&self, other: &AnimatableValue) -> bool {
        match (self, other) {
            (AnimatableValue::Val(a), AnimatableValue::Val(b)) => val_approx_eq(*a, *b),
            (AnimatableValue::F32(a), AnimatableValue::F32(b)) => (a - b).abs() <= 0.001,
            (AnimatableValue::Color(a), AnimatableValue::Color(b)) => color_approx_eq(*a, *b),
            (AnimatableValue::ShadowList(a), AnimatableValue::ShadowList(b)) => {
                shadow_list_approx_eq(a, b)
            }
            _ => false,
        }
    }

    /// Produce a new `AnimatableValue` with the same type/variant but a different f32 payload.
    /// For `F32(x)` → `F32(f)`, for `Val(Percent(x))` → `Val(Percent(f))`, etc.
    pub fn with_f32(&self, f: f32) -> AnimatableValue {
        match self {
            AnimatableValue::F32(_) => AnimatableValue::F32(f),
            AnimatableValue::Val(v) => AnimatableValue::Val(match v {
                Val::Px(_) => Val::Px(f),
                Val::Percent(_) => Val::Percent(f),
                Val::Vw(_) => Val::Vw(f),
                Val::Vh(_) => Val::Vh(f),
                Val::VMin(_) => Val::VMin(f),
                Val::VMax(_) => Val::VMax(f),
                Val::Em(_) => Val::Em(f),
                Val::Rem(_) => Val::Rem(f),
                Val::Auto => Val::Auto,
            }),
            other => other.clone(),
        }
    }
}

/// The internal animation state of a transition.
#[derive(Debug, Clone)]
pub enum TransitionState {
    /// Standard timed transition: interpolates from→to over a fixed duration.
    Eased {
        from: AnimatableValue,
        to: AnimatableValue,
        duration_secs: f32,
        delay_secs: f32,
        easing: EaseFn,
        elapsed: f32,
    },
    /// Velocity-based damped spring (ODE integration per frame).
    /// Supports retargeting: when target changes mid-animation, velocity is preserved.
    ///
    /// It keeps the distance from the target, because steps near a large target
    /// may be too small for the value itself to change.
    PhysicsSpring {
        offset: f32,
        velocity: f32,
        target: AnimatableValue,
        stiffness: f32,
        damping: f32,
    },
}

/// A single active transition being animated.
#[derive(Debug, Clone)]
pub struct ActiveTransition {
    pub prop: AnimatableProp,
    pub state: TransitionState,
}

impl ActiveTransition {
    /// Advance the animation by `delta` seconds.
    pub fn tick(&mut self, delta: f32) {
        match &mut self.state {
            TransitionState::Eased { elapsed, .. } => {
                *elapsed += delta;
            }
            TransitionState::PhysicsSpring {
                offset,
                velocity,
                stiffness,
                damping,
                ..
            } => {
                (*offset, *velocity) = spring_step(*offset, *velocity, *stiffness, *damping, delta);
            }
        }
    }

    /// Compute the current interpolated value.
    pub fn current_value(&self) -> AnimatableValue {
        match &self.state {
            TransitionState::Eased {
                from,
                to,
                duration_secs,
                delay_secs,
                easing,
                elapsed,
            } => {
                let progress =
                    ((elapsed - delay_secs) / duration_secs.max(f32::EPSILON)).clamp(0.0, 1.0);
                if progress <= 0.0 {
                    return from.clone();
                }
                let eased = easing.sample(progress);
                from.interpolate(to, eased)
            }
            TransitionState::PhysicsSpring { offset, target, .. } => {
                target.with_f32(target.inner_f32().unwrap_or(0.0) + offset)
            }
        }
    }

    /// Whether this transition has completed.
    pub fn is_complete(&self) -> bool {
        match &self.state {
            TransitionState::Eased {
                duration_secs,
                delay_secs,
                elapsed,
                ..
            } => *elapsed >= *delay_secs + *duration_secs,
            TransitionState::PhysicsSpring {
                offset,
                velocity,
                target,
                ..
            } => {
                // A large f32 can't show anything closer than this.
                let size = target.inner_f32().unwrap_or(0.0).abs();
                let precision = (size * 1e-6).max(0.001);
                offset.abs() <= precision && velocity.abs() <= precision * 10.0
            }
        }
    }
}

/// Values of all animatable properties of an entity.
pub type Values = Vec<(AnimatableProp, AnimatableValue)>;

fn lookup(values: &Values, prop: AnimatableProp) -> Option<&AnimatableValue> {
    values.iter().find(|(p, _)| *p == prop).map(|(_, v)| v)
}

/// Component tracking the animatable properties of an entity, and all active
/// transitions between their values.
#[derive(Component, Debug, Default)]
pub struct ActiveTransitions {
    transitions: Vec<ActiveTransition>,
    /// What each property is according to the props, once transitions are over.
    /// Empty until the props have been looked at.
    targets: Values,
}

impl ActiveTransitions {
    /// Take the values that properties have according to new props, and start
    /// transitions for those that changed. Those that didn't go on as before.
    ///
    /// `visible` limits a value to where it makes a difference, so that no time
    /// is spent beyond. It gets all values that go with it. Transitions still
    /// end at the real one.
    pub fn set_targets(
        &mut self,
        config: &TransitionConfig,
        targets: Values,
        visible: impl Fn(AnimatableProp, &AnimatableValue, &Values) -> AnimatableValue,
    ) {
        let old = std::mem::replace(&mut self.targets, targets);
        for (prop, target) in &self.targets {
            let running = self.transitions.iter().position(|t| t.prop == *prop);
            let rule = config.find_rule(*prop);
            let before = lookup(&old, *prop);
            if rule.is_some() && before.is_some_and(|b| b.approx_eq(target)) {
                continue;
            }
            let running = running.map(|i| self.transitions.swap_remove(i));
            let (Some(rule), Some(before)) = (rule, before) else {
                continue;
            };

            let from = match &running {
                Some(t) => t.current_value(),
                None => visible(*prop, before, &old),
            };
            let to = visible(*prop, target, &self.targets);
            // Nothing is nothing in any unit.
            let (from, to) = (from.zero_like(&to), to.zero_like(&from));
            if !from.can_reach(&to) || from.approx_eq(&to) {
                continue;
            }
            let state = match rule.transition_type {
                TransitionType::Eased {
                    duration_secs,
                    delay_secs,
                    easing,
                } if duration_secs + delay_secs > 0.0 => TransitionState::Eased {
                    from,
                    to,
                    duration_secs,
                    delay_secs,
                    easing,
                    elapsed: 0.0,
                },
                TransitionType::PhysicsSpring {
                    stiffness,
                    damping,
                    velocity: start,
                } => {
                    // Springs only work for numbers.
                    let (Some(from), Some(target)) = (from.inner_f32(), to.inner_f32()) else {
                        continue;
                    };
                    // A spring that gets a new target keeps its velocity.
                    let velocity = match running.map(|t| t.state) {
                        Some(TransitionState::PhysicsSpring { velocity, .. }) => velocity,
                        _ => start,
                    };
                    TransitionState::PhysicsSpring {
                        offset: from - target,
                        velocity,
                        target: to,
                        stiffness,
                        damping,
                    }
                }
                _ => continue,
            };
            debug!("transition of {prop:?} started: {state:?}");
            self.transitions
                .push(ActiveTransition { prop: *prop, state });
        }
    }

    /// Whether nobody has looked at the props yet.
    pub fn is_new(&self) -> bool {
        self.targets.is_empty()
    }

    /// Whether any transition is going on.
    pub fn is_running(&self) -> bool {
        !self.transitions.is_empty()
    }

    /// Advance all transitions. Returns the new values of their properties.
    pub fn tick(&mut self, delta: f32) -> Values {
        let targets = &self.targets;
        let mut values = Vec::new();
        self.transitions.retain_mut(|t| {
            t.tick(delta);
            let done = t.is_complete();
            let value = match lookup(targets, t.prop) {
                Some(target) if done => target.clone(),
                _ => t.current_value(),
            };
            values.push((t.prop, value));
            !done
        });
        values
    }

    /// The current value of a property.
    pub fn value(&self, prop: AnimatableProp) -> Option<AnimatableValue> {
        let running = self.transitions.iter().find(|t| t.prop == prop);
        match running {
            Some(t) => Some(t.current_value()),
            None => lookup(&self.targets, prop).cloned(),
        }
    }

    /// The current values of all properties.
    pub fn values(&self) -> impl Iterator<Item = (AnimatableProp, AnimatableValue)> {
        self.targets
            .iter()
            .filter_map(|(prop, _)| Some((*prop, self.value(*prop)?)))
    }

    /// The current value of a property that is a number, or 0.
    pub fn f32(&self, prop: AnimatableProp) -> f32 {
        self.value(prop).and_then(|v| v.as_f32()).unwrap_or(0.0)
    }
}

// ---------------------------------------------------------------------------
// Interpolation helpers
// ---------------------------------------------------------------------------

/// Linearly interpolate between two `Val` values.
/// Only same-variant Vals (Px↔Px, Percent↔Percent, etc.) interpolate smoothly.
/// Mismatched variants snap to `b` (matches CSS behavior).
fn lerp_val(a: Val, b: Val, t: f32) -> Val {
    match (a, b) {
        (Val::Px(a), Val::Px(b)) => Val::Px(a + (b - a) * t),
        (Val::Percent(a), Val::Percent(b)) => Val::Percent(a + (b - a) * t),
        (Val::Vw(a), Val::Vw(b)) => Val::Vw(a + (b - a) * t),
        (Val::Vh(a), Val::Vh(b)) => Val::Vh(a + (b - a) * t),
        (Val::VMin(a), Val::VMin(b)) => Val::VMin(a + (b - a) * t),
        (Val::VMax(a), Val::VMax(b)) => Val::VMax(a + (b - a) * t),
        // Mismatched variants: snap to target
        (_, b) => b,
    }
}

/// Linearly interpolate between two colors in sRGB space.
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let a = a.to_srgba();
    let b = b.to_srgba();
    Color::srgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

/// Interpolate two shadow lists per CSS spec: pad shorter list with transparent zeros,
/// then interpolate each pair 1:1.
fn interpolate_shadow_lists(a: &[ByoShadow], b: &[ByoShadow], t: f32) -> Vec<ByoShadow> {
    let max_len = a.len().max(b.len());
    (0..max_len)
        .map(|i| {
            let sa = a.get(i).unwrap_or(&ByoShadow::TRANSPARENT_ZERO);
            let sb = b.get(i).unwrap_or(&ByoShadow::TRANSPARENT_ZERO);
            sa.interpolate(sb, t)
        })
        .collect()
}

/// Approximate equality for `Val` values (avoids spurious transitions).
pub fn val_approx_eq(a: Val, b: Val) -> bool {
    match (a, b) {
        (Val::Auto, Val::Auto) => true,
        (Val::Px(a), Val::Px(b)) => (a - b).abs() < 0.01,
        (Val::Percent(a), Val::Percent(b)) => (a - b).abs() < 0.01,
        (Val::Vw(a), Val::Vw(b)) => (a - b).abs() < 0.01,
        (Val::Vh(a), Val::Vh(b)) => (a - b).abs() < 0.01,
        (Val::VMin(a), Val::VMin(b)) => (a - b).abs() < 0.01,
        (Val::VMax(a), Val::VMax(b)) => (a - b).abs() < 0.01,
        _ => false,
    }
}

/// Approximate equality for `Color` values.
pub fn color_approx_eq(a: Color, b: Color) -> bool {
    let a = a.to_srgba();
    let b = b.to_srgba();
    (a.red - b.red).abs() < 0.005
        && (a.green - b.green).abs() < 0.005
        && (a.blue - b.blue).abs() < 0.005
        && (a.alpha - b.alpha).abs() < 0.005
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolate_f32() {
        let a = AnimatableValue::F32(0.0);
        let b = AnimatableValue::F32(100.0);
        let mid = a.interpolate(&b, 0.5);
        assert_eq!(mid.as_f32(), Some(50.0));
    }

    #[test]
    fn interpolate_val_px() {
        let a = AnimatableValue::Val(Val::Px(0.0));
        let b = AnimatableValue::Val(Val::Px(200.0));
        let mid = a.interpolate(&b, 0.25);
        assert_eq!(mid.as_val(), Some(Val::Px(50.0)));
    }

    #[test]
    fn interpolate_val_percent() {
        let a = AnimatableValue::Val(Val::Percent(0.0));
        let b = AnimatableValue::Val(Val::Percent(100.0));
        let mid = a.interpolate(&b, 0.5);
        assert_eq!(mid.as_val(), Some(Val::Percent(50.0)));
    }

    #[test]
    fn interpolate_val_mismatch_snaps() {
        let a = AnimatableValue::Val(Val::Px(100.0));
        let b = AnimatableValue::Val(Val::Percent(50.0));
        let result = a.interpolate(&b, 0.5);
        assert_eq!(result.as_val(), Some(Val::Percent(50.0)));
    }

    #[test]
    fn interpolate_color() {
        let a = AnimatableValue::Color(Color::srgba(0.0, 0.0, 0.0, 1.0));
        let b = AnimatableValue::Color(Color::srgba(1.0, 1.0, 1.0, 1.0));
        let mid = a.interpolate(&b, 0.5);
        let c = mid.as_color().unwrap().to_srgba();
        assert!((c.red - 0.5).abs() < 0.01);
        assert!((c.green - 0.5).abs() < 0.01);
        assert!((c.blue - 0.5).abs() < 0.01);
    }

    #[test]
    fn val_approx_eq_same() {
        assert!(val_approx_eq(Val::Px(100.0), Val::Px(100.001)));
        assert!(!val_approx_eq(Val::Px(100.0), Val::Px(200.0)));
    }

    #[test]
    fn val_approx_eq_different_types() {
        assert!(!val_approx_eq(Val::Px(100.0), Val::Percent(100.0)));
    }

    #[test]
    fn active_transition_delay() {
        let t = ActiveTransition {
            prop: AnimatableProp::Width,
            state: TransitionState::Eased {
                from: AnimatableValue::F32(0.0),
                to: AnimatableValue::F32(100.0),
                duration_secs: 1.0,
                delay_secs: 0.5,
                easing: EaseFn::Linear,
                elapsed: 0.3, // still in delay
            },
        };
        assert_eq!(t.current_value().as_f32(), Some(0.0));
    }

    #[test]
    fn active_transition_midway() {
        let t = ActiveTransition {
            prop: AnimatableProp::Width,
            state: TransitionState::Eased {
                from: AnimatableValue::F32(0.0),
                to: AnimatableValue::F32(100.0),
                duration_secs: 1.0,
                delay_secs: 0.0,
                easing: EaseFn::Linear,
                elapsed: 0.5,
            },
        };
        let v = t.current_value().as_f32().unwrap();
        assert!((v - 50.0).abs() < 0.01);
    }

    // --- Physics spring tests ---

    #[test]
    fn physics_spring_current_value() {
        let t = ActiveTransition {
            prop: AnimatableProp::TranslateX,
            state: TransitionState::PhysicsSpring {
                offset: -50.0,
                velocity: 10.0,
                target: AnimatableValue::F32(100.0),
                stiffness: 100.0,
                damping: 12.0,
            },
        };
        assert_eq!(t.current_value().as_f32(), Some(50.0));
        assert!(!t.is_complete());
    }

    #[test]
    fn physics_spring_settled() {
        let t = ActiveTransition {
            prop: AnimatableProp::TranslateX,
            state: TransitionState::PhysicsSpring {
                offset: 0.0005,
                velocity: 0.005,
                target: AnimatableValue::F32(100.0),
                stiffness: 100.0,
                damping: 12.0,
            },
        };
        assert!(t.is_complete());
    }

    #[test]
    fn physics_spring_tick_moves_towards_target() {
        let mut t = ActiveTransition {
            prop: AnimatableProp::TranslateX,
            state: TransitionState::PhysicsSpring {
                offset: -100.0,
                velocity: 0.0,
                target: AnimatableValue::F32(100.0),
                stiffness: 100.0,
                damping: 12.0,
            },
        };
        // Tick a few frames
        for _ in 0..100 {
            t.tick(1.0 / 60.0);
        }
        let v = t.current_value().as_f32().unwrap();
        // Should be close to target after ~1.67s of simulation
        assert!(
            (v - 100.0).abs() < 5.0,
            "spring should approach target, got {v}"
        );
    }

    fn config(transition: &str) -> TransitionConfig {
        TransitionConfig {
            rules: crate::transition::config::parse_transition_prop(transition),
        }
    }

    fn set(active: &mut ActiveTransitions, transition: &str, props: &[(AnimatableProp, f32)]) {
        let values = props.iter().map(|(p, v)| (*p, AnimatableValue::F32(*v)));
        active.set_targets(&config(transition), values.collect(), |_, v, _| v.clone());
    }

    fn run(active: &mut ActiveTransitions, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            active.tick(1.0 / 60.0);
        }
    }

    const X: AnimatableProp = AnimatableProp::TranslateX;
    const Y: AnimatableProp = AnimatableProp::TranslateY;

    #[test]
    fn unrelated_changes_dont_disturb_transitions() {
        let mut a = ActiveTransitions::default();
        set(&mut a, "all 1s linear", &[(X, 0.0), (Y, 0.0)]);
        assert!(!a.is_running());
        set(&mut a, "all 1s linear", &[(X, 100.0), (Y, 0.0)]);
        run(&mut a, 0.5);
        set(&mut a, "all 1s linear", &[(X, 100.0), (Y, 50.0)]);
        run(&mut a, 0.25);
        assert!((a.f32(X) - 75.0).abs() < 1.0);
        assert!((a.f32(Y) - 12.5).abs() < 1.0);
    }

    #[test]
    fn transition_can_be_reverted_or_dropped() {
        let mut a = ActiveTransitions::default();
        set(&mut a, "all 1s linear", &[(X, 0.0)]);
        set(&mut a, "all 1s linear", &[(X, 100.0)]);
        run(&mut a, 0.5);
        set(&mut a, "all 1s linear", &[(X, 0.0)]);
        assert!((a.f32(X) - 50.0).abs() < 1.0);
        run(&mut a, 1.1);
        assert_eq!(a.f32(X), 0.0);
        assert!(!a.is_running());

        set(&mut a, "all 1s linear", &[(X, 100.0)]);
        run(&mut a, 0.5);
        set(&mut a, "", &[(X, 100.0)]);
        assert!(!a.is_running());
        assert_eq!(a.f32(X), 100.0);
    }

    #[test]
    fn transition_ends_at_the_real_target() {
        let mut a = ActiveTransitions::default();
        let config = config("all 1s linear");
        let limit = |_, v: &AnimatableValue, _: &Values| v.with_f32(v.as_f32().unwrap().min(10.0));
        a.set_targets(&config, vec![(X, AnimatableValue::F32(0.0))], limit);
        a.set_targets(&config, vec![(X, AnimatableValue::F32(9999.0))], limit);
        run(&mut a, 0.5);
        assert!((a.f32(X) - 5.0).abs() < 0.5);
        run(&mut a, 0.6);
        assert_eq!(a.f32(X), 9999.0);
    }

    #[test]
    fn spring_keeps_velocity_with_new_target() {
        let mut a = ActiveTransitions::default();
        let spring = "all physics-spring(100,12)";
        set(&mut a, spring, &[(X, 0.0)]);
        set(&mut a, spring, &[(X, 100.0)]);
        run(&mut a, 0.2);
        let before = a.f32(X);
        set(&mut a, spring, &[(X, -100.0)]);
        a.tick(1.0 / 60.0);
        assert!(a.f32(X) > before, "still moves the same way");
        run(&mut a, 5.0);
        assert_eq!(a.f32(X), -100.0);
    }

    #[test]
    fn everything_settles() {
        for k in ["0", "-5", "0.1", "100", "1e30"] {
            for d in ["-1", "0", "0.001", "12", "20", "1e4", "1e30"] {
                for kind in ["spring", "physics-spring"] {
                    let transition = format!("all {kind}({k},{d})");
                    let mut a = ActiveTransitions::default();
                    set(&mut a, &transition, &[(X, 0.0)]);
                    set(&mut a, &transition, &[(X, 1e6)]);
                    for _ in 0..200 * 30 {
                        a.tick(1.0 / 30.0);
                        assert!(a.f32(X).is_finite(), "{transition}");
                        assert!(a.f32(X).abs() <= 2.1e6, "{transition}: {}", a.f32(X));
                    }
                    assert!(!a.is_running(), "{transition}: {}", a.f32(X));
                    assert_eq!(a.f32(X), 1e6);
                }
            }
        }
    }
}
