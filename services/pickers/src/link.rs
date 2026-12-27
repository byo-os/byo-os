//! What everything with a color has in common: the object of the app, its `value`, and the `group` of those that show the
//! same color.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::get;

use crate::color::Color;
use crate::cx::{Cx, Step, Told};
use crate::tone::Tone;

pub struct Link {
    pub number: u64,
    pub object: String,
    /// Without another one, it is the object itself, so that others can say its ID.
    pub group: String,
    /// What the app has said last. It only counts if it is something else.
    given: Option<String>,
}

impl Link {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            number,
            object: object.to_owned(),
            group: String::new(),
            given: None,
        }
    }

    /// The color, if the app or the group has another one
    pub fn props(&mut self, props: &[Prop], tone: &Tone, cx: &mut Cx) -> Option<Tone> {
        let group = get(props, "group").map_or_else(
            || self.object.clone(),
            |group| crate::whole(group, &self.object),
        );
        let joins = group != self.group;
        self.group = group;
        let value = get(props, "value").map(str::to_owned);
        let is_new = value != self.given;
        self.given = value;
        let color = self.given.as_deref().filter(|_| is_new);
        if let Some(color) = color.and_then(Color::parse) {
            let tone = tone.with(color);
            let old = cx.groups.insert(self.group.clone(), tone);
            if old.is_none_or(|o| o.color != tone.color) {
                cx.steps.push(Step {
                    from: self.number,
                    group: self.group.clone(),
                    tone,
                    told: Told::Nothing,
                    owner: None,
                });
            }
            return Some(tone);
        }
        cx.groups.get(&self.group).copied().filter(|_| joins)
    }

    /// Someone has chosen a color here.
    pub fn tell(&self, told: Told, tone: Tone, cx: &mut Cx) {
        if told == Told::Nothing {
            return;
        }
        self.emit(told, tone, cx);
        cx.groups.insert(self.group.clone(), tone);
        cx.steps.push(Step {
            from: self.number,
            group: self.group.clone(),
            tone,
            told,
            owner: None,
        });
    }

    fn emit(&self, told: Told, tone: Tone, cx: &mut Cx) {
        let kind = match told {
            Told::Nothing => return,
            Told::Input => "input",
            Told::Change => "change",
        };
        cx.emit(kind, &self.object, &[val("value", tone.color.hex())]);
    }

    /// The color that something else in the group has got. If that was the panel, and this has it, the app hears it.
    pub fn follow(&self, step: &Step, cx: &mut Cx) -> Option<Tone> {
        if step.group != self.group {
            return None;
        }
        if step.owner == Some(self.number) {
            self.emit(step.told, step.tone, cx);
        }
        Some(step.tone)
    }
}
