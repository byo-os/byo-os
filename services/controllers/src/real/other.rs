//! Controllers of a Mac and Windows, through gilrs.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use byo_pads::names::{Button, Lettering};
use byo_pads::state::State;
use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::{Axis, EventType, GamepadId, Gilrs};
use tracing::warn;

use super::{Info, News, Tell};

const BUTTONS: [(gilrs::Button, Button); 19] = [
    (gilrs::Button::South, Button::South),
    (gilrs::Button::East, Button::East),
    (gilrs::Button::North, Button::North),
    (gilrs::Button::West, Button::West),
    (gilrs::Button::C, Button::C),
    (gilrs::Button::Z, Button::Z),
    (gilrs::Button::LeftTrigger, Button::LeftTrigger),
    (gilrs::Button::RightTrigger, Button::RightTrigger),
    (gilrs::Button::LeftTrigger2, Button::LeftTrigger2),
    (gilrs::Button::RightTrigger2, Button::RightTrigger2),
    (gilrs::Button::Select, Button::Select),
    (gilrs::Button::Start, Button::Start),
    (gilrs::Button::Mode, Button::Mode),
    (gilrs::Button::LeftThumb, Button::LeftThumb),
    (gilrs::Button::RightThumb, Button::RightThumb),
    (gilrs::Button::DPadUp, Button::DPadUp),
    (gilrs::Button::DPadDown, Button::DPadDown),
    (gilrs::Button::DPadLeft, Button::DPadLeft),
    (gilrs::Button::DPadRight, Button::DPadRight),
];

/// How often we look whether something should rumble
const WAIT: Duration = Duration::from_millis(50);

struct Rumble {
    id: GamepadId,
    strong: f32,
    weak: f32,
    time: u16,
}

pub struct Handle {
    id: GamepadId,
    sender: Sender<Rumble>,
}

impl Handle {
    /// These systems don't let anyone have one alone.
    pub fn grab(&self, _: bool) -> bool {
        false
    }

    pub fn rumble(&mut self, strong: f32, weak: f32, time: u16) {
        let id = self.id;
        let _ = self.sender.send(Rumble {
            id,
            strong,
            weak,
            time,
        });
    }
}

pub struct Devices;

impl Devices {
    pub fn new(tell: Tell) -> Self {
        std::thread::spawn(move || match Gilrs::new() {
            Ok(all) => run(all, &tell),
            Err(error) => warn!("there are no controllers: {error}"),
        });
        Self
    }

    pub fn look_again(&self) -> bool {
        false
    }
}

pub fn battery(_: &Path) -> Option<(u8, bool)> {
    None
}

fn info(all: &Gilrs, id: GamepadId) -> Info {
    let pad = all.gamepad(id);
    let (vendor, product) = (pad.vendor_id().unwrap_or(0), pad.product_id().unwrap_or(0));
    let has = |button| pad.button_code(button).is_some();
    let buttons = BUTTONS.iter().filter(|(theirs, _)| has(*theirs));
    let sticks = [Axis::LeftStickX, Axis::RightStickX].iter();
    Info {
        key: id.to_string(),
        name: pad.name().to_owned(),
        lettering: Lettering::of(vendor, pad.name()),
        buttons: buttons.map(|(_, ours)| *ours).collect(),
        sticks: sticks.filter(|a| pad.axis_code(**a).is_some()).count(),
        can_rumble: pad.is_ff_supported(),
        kind: format!("{vendor:04x}-{product:04x}"),
        path: None,
    }
}

fn state(all: &Gilrs, id: GamepadId) -> State {
    let pad = all.gamepad(id);
    let mut state = State::default();
    for (theirs, ours) in BUTTONS {
        if let Some(data) = pad.button_data(theirs) {
            let pressed = f32::from(u8::from(data.is_pressed()));
            state.set(ours, data.value().max(pressed));
        }
    }
    let axis = |axis| pad.value(axis);
    state.left = [axis(Axis::LeftStickX), axis(Axis::LeftStickY)];
    state.right = [axis(Axis::RightStickX), axis(Axis::RightStickY)];
    state.z = [axis(Axis::LeftZ), axis(Axis::RightZ)];
    let cross = [axis(Axis::DPadX), axis(Axis::DPadY)];
    if cross != [0.0, 0.0] {
        state.set_dpad(cross);
    }
    state
}

fn effect(all: &mut Gilrs, rumble: &Rumble) -> Option<Effect> {
    let level = |v: f32| (v.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    let scheduling = Replay {
        play_for: Ticks::from_ms(rumble.time.into()),
        ..Default::default()
    };
    let one = |kind| BaseEffect {
        kind,
        scheduling,
        ..Default::default()
    };
    let mut builder = EffectBuilder::new();
    builder
        .add_effect(one(BaseEffectType::Strong {
            magnitude: level(rumble.strong),
        }))
        .add_effect(one(BaseEffectType::Weak {
            magnitude: level(rumble.weak),
        }))
        .repeat(gilrs::ff::Repeat::For(Ticks::from_ms(rumble.time.into())))
        .gamepads(&[rumble.id]);
    builder.finish(all).ok()
}

fn run(mut all: Gilrs, tell: &Tell) {
    let (sender, rumbles) = mpsc::channel();
    let add = |all: &Gilrs, id| {
        let sender = sender.clone();
        tell(News::Added(info(all, id), Some(Handle { id, sender })));
        tell(News::Changed(id.to_string(), Box::new(state(all, id))));
    };
    let here: Vec<GamepadId> = all.gamepads().map(|(id, _)| id).collect();
    here.iter().for_each(|id| add(&all, *id));
    // An effect ends if nobody has it any more.
    let mut playing: HashMap<GamepadId, Effect> = HashMap::new();
    loop {
        let event = all.next_event_blocking(Some(WAIT));
        while let Ok(rumble) = rumbles.try_recv() {
            playing.remove(&rumble.id);
            if rumble.time > 0
                && let Some(effect) = effect(&mut all, &rumble)
            {
                let _ = effect.play();
                playing.insert(rumble.id, effect);
            }
        }
        let Some(event) = event else {
            continue;
        };
        match event.event {
            EventType::Connected if !here.contains(&event.id) => add(&all, event.id),
            EventType::Connected => {}
            EventType::Disconnected => tell(News::Removed(event.id.to_string())),
            _ => {
                let state = state(&all, event.id);
                tell(News::Changed(event.id.to_string(), Box::new(state)));
            }
        }
    }
}
