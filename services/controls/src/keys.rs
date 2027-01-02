//! What buttons, checkboxes and sliders do with keys once they have the focus. See “Keys” in
//! `CONTROLS.md`. Which of them gets it is up to the compositor.

use super::*;
use crate::pointer::SETTLES;

/// What such a control can be told
pub const EVENTS: &str =
    "pointerdown,pointerup,pointerenter,pointerleave,click,keydown,keyup,focus,blur";
/// The same for what has other parts for the pointer
pub const KEY_EVENTS: &str = "keydown,keyup,focus,blur";

/// The props of what gets the focus with Tab, if someone uses the keyboard for controls. What has
/// `own_arrows` is a stop of its own in a toolbar.
pub fn focusable(own_arrows: bool) -> Vec<Prop> {
    let mut props = vec![Prop::val("focusable", "controls")];
    // With a controller, arrows are only for it after Enter.
    let own = ["focus-group", "focus-enter"].map(Prop::flag);
    props.extend(own.into_iter().filter(|_| own_arrows));
    props
}

/// How far a key moves a slider
fn slide(key: &str, state: &ControlState) -> Option<f64> {
    let (min, max) = (state.slider_min(), state.slider_max());
    let step = match state.slider_step() {
        step if step > 0.0 => step,
        _ => (max - min) / 100.0,
    };
    let now = state.slider_position().unwrap_or((min + max) / 2.0);
    let new = match key {
        "ArrowRight" | "ArrowUp" => now + step,
        "ArrowLeft" | "ArrowDown" => now - step,
        "PageUp" => now + 10.0 * step,
        "PageDown" => now - 10.0 * step,
        "Home" => min,
        "End" => max,
        _ => return None,
    };
    // It isn't always one of the steps, so nobody would come by it.
    let is_between = |mark: &f64| (now < *mark && *mark < new) || (new < *mark && *mark < now);
    let is_step = !matches!(key, "Home" | "End");
    if let Some(mark) = state.slider_mark().filter(|m| is_step && is_between(m)) {
        return Some(mark);
    }
    Some(state.snap_slider_value(new))
}

impl StdinHandler {
    fn answer_key(&mut self, kind: &str, seq: u64, handled: bool) -> io::Result<()> {
        self.answer(kind, seq, handled.into())
    }

    /// Draw a control as it is now.
    fn redraw(&mut self, id: &str) -> io::Result<()> {
        let Some(state) = self.daemon.get(id) else {
            return Ok(());
        };
        Emitter::new(&mut self.stdout).frame(|em| emit_visual_patch(em, state))
    }

    pub fn on_focus(
        &mut self,
        kind: &str,
        seq: u64,
        id: &str,
        is_directed: bool,
    ) -> io::Result<()> {
        if let Some(state) = self.daemon.get_mut(id) {
            state.has_focus = kind == "focus";
            state.is_directed = is_directed;
            state.let_go();
        }
        self.answer_key(kind, seq, true)?;
        self.redraw(id)
    }

    pub fn on_key_down(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        byo_read_props!(props, key: String = "key");
        let has = |name: &str| props.iter().any(|p| p.key() == name);
        let has_mods = ["mod-ctrl", "mod-alt", "mod-meta"].into_iter().any(has);
        let Some(state) = self.daemon.get_mut(id).filter(|s| !s.disabled && !has_mods) else {
            return self.answer_key("keydown", seq, false);
        };
        let handled = match (state.kind(), key.as_str()) {
            (ControlKind::Button | ControlKind::Checkbox, " ") => {
                // It may still be held from what has given it the focus.
                if !has("repeat") {
                    state.hold();
                }
                true
            }
            (_, "Escape") => state.let_go(),
            (ControlKind::Slider, key) => {
                let Some(value) = slide(key, state) else {
                    return self.answer_key("keydown", seq, false);
                };
                self.answer_key("keydown", seq, true)?;
                return self.slide_to(id, value);
            }
            // Enter is for the default button of the window. If there is none, the compositor makes a
            // click of it.
            _ => false,
        };
        self.answer_key("keydown", seq, handled)?;
        match handled {
            true => self.redraw(id),
            false => Ok(()),
        }
    }

    /// As with the pointer, something only happens when it is released.
    pub fn on_key_up(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        byo_read_props!(props, key: String = "key");
        let state = self.daemon.get_mut(id).filter(|_| key == " ");
        if !state.is_some_and(ControlState::let_go) {
            return self.answer_key("keyup", seq, false);
        }
        self.redraw(id)?;
        self.on_click("keyup", seq, id, props)
    }

    /// A key has moved a slider, which is done at once.
    pub fn slide_to(&mut self, id: &str, new: f64) -> io::Result<()> {
        let Some(state) = self.daemon.get_mut(id) else {
            return Ok(());
        };
        let now = state.slider_position();
        if now.is_some_and(|now| (now - new).abs() <= f64::EPSILON) {
            return Ok(());
        }
        // What an app says itself, it has to change itself.
        let is_controlled = state.is_controlled_slider();
        if !is_controlled && let KindState::Slider { value, .. } = &mut state.kind_state {
            *value = Some(new);
        }
        if is_controlled && let KindState::Slider { drag_value, .. } = &mut state.kind_state {
            *drag_value = Some(new);
        }
        let settles = is_controlled.then(|| format!("{}-settle", state.id_prefix));
        let kinds = [EventKind::Input, EventKind::Change];
        let wanted = kinds.map(|k| state.app_wants_event(&k).then_some(k));
        let value = [Prop::val("value", new.to_string())];
        for kind in wanted.into_iter().flatten() {
            let seq = self.daemon.next_seq(kind.as_str());
            Emitter::new(&mut self.stdout).frame(|em| em.event(kind.as_str(), seq, id, &value))?;
        }
        if let Some(timer) = settles {
            let delay = [Prop::val("delay", SETTLES)];
            Emitter::new(&mut self.stdout).frame(|em| em.upsert("timer", &timer, &delay))?;
        }
        self.redraw(id)
    }

    /// An app that hasn't said the value that someone has chosen by now doesn't want it.
    pub fn settle_slider(&mut self, id: &str) -> io::Result<()> {
        let state = self.daemon.get_mut(id);
        match state.is_some_and(ControlState::settle_slider) {
            true => self.redraw(id),
            false => Ok(()),
        }
    }
}
