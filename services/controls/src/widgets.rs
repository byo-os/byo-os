//! The controls of `forms.rs` as widgets of a platform. See `platforms/WIDGETS.md`.

use std::io;

use byo::protocol::Prop;
use byo_kit::native::Native;
use byo_kit::props::get;
use byo_kit::tr;

use super::{Form, Forms, Out, frame, show};
use crate::native::{common, input, options};
use crate::state::number;

impl Form {
    /// Which widget it is, if the platform has one for it
    pub(super) fn widget(&self, native: &Native) -> Option<&'static str> {
        let name = match self.kind.as_str() {
            "switch" => "switch",
            "radio-group" => "radio-group",
            "segmented" if self.is_menu => "select",
            "segmented" => "segmented",
            "tabs" if self.is_menu => "select",
            // On some platforms, both are the same.
            "tabs" if native.has("tabs") => "tabs",
            "tabs" => "segmented",
            "stepper" => "stepper",
            "progress-bar" => "progress-bar",
            _ => return None,
        };
        native.has(name).then_some(name)
    }

    pub(super) fn native_props(&self, widget: &'static str) -> Vec<Prop> {
        let mut props = common(widget, &self.props);
        if self.kind == "tabs" {
            // Its own is for all of it, with the pages.
            props.retain(|p| p.key() != "class");
            let class = match self.fills() {
                true => "w-full min-w-0 shrink-0",
                false => "max-w-full min-w-0 shrink-0",
            };
            props.push(Prop::val("class", class));
        }
        let amount = |name: &'static str, value: f64| Prop::val(name, show(value));
        match self.kind.as_str() {
            "switch" => props.extend(self.is_on().then(|| Prop::flag("checked"))),
            "stepper" => {
                props.push(amount("value", self.amount()));
                if !self.is("plain") {
                    let text = format!("{}{}", show(self.amount()), self.get("unit"));
                    props.push(Prop::val("text", text));
                }
                let step = self.number("step").filter(|s| *s > 0.0).unwrap_or(1.0);
                props.push(amount("step", step));
                for name in ["min", "max"] {
                    props.extend(self.number(name).map(|value| amount(name, value)));
                }
                // What its buttons are called for those who don't see them
                props.push(Prop::val("less-label", tr!("Decrease")));
                props.push(Prop::val("more-label", tr!("Increase")));
            }
            "progress-bar" => {
                props.extend(self.done().map(|done| amount("value", done)));
                for name in ["detail", "state"] {
                    let value = self.get(name);
                    props.extend((!value.is_empty()).then(|| Prop::val(name, value.to_owned())));
                }
                let state = match self.get("state") {
                    "error" => Some(tr!("Error")),
                    "paused" => Some(tr!("Paused")),
                    _ => None,
                };
                props.extend(state.map(|name| Prop::val("state-label", name)));
                // One can do nothing with it.
                return props;
            }
            _ => {
                let lines = self.get("options").lines().filter(|l| !l.is_empty());
                props.push(options(lines, None));
                let all = self.options();
                let chosen = self.chosen().and_then(|i| all.get(i));
                props.extend(chosen.map(|(value, _)| Prop::val("value", (*value).to_owned())));
                props.extend(self.is("inline").then(|| Prop::flag("inline")));
            }
        }
        let own_arrows = self.kind != "switch";
        props.extend(input(self.is("disabled"), self.has_focus, own_arrows, ""));
        props
    }

    /// What someone wants its value to be, who has pressed or changed the widget
    pub(super) fn wanted(&self, event: &[Prop]) -> Option<String> {
        let value = get(event, "value");
        match self.kind.as_str() {
            "switch" => {
                let is_on = get(event, "checked").map(|v| v != "false");
                Some(is_on.unwrap_or(!self.is_on()).to_string())
            }
            "stepper" => {
                let min = self.number("min").unwrap_or(f64::MIN);
                let max = self.number("max").unwrap_or(f64::MAX).max(min);
                Some(show(number(value?)?.clamp(min, max)))
            }
            _ => {
                let options = self.options();
                let option = options.iter().find(|(v, _)| Some(*v) == value);
                option.map(|(v, _)| (*v).to_owned())
            }
        }
    }
}

impl Forms {
    /// There are other widgets now, or people want another look.
    pub fn set_native(&mut self, out: Out, native: &Native) -> io::Result<()> {
        self.native = native.clone();
        frame(out, |em| {
            for form in self.forms.values_mut() {
                let widget = form.widget(native);
                if form.native == widget {
                    continue;
                }
                let has_swept = form.sweeps();
                if form.held.take().is_some() {
                    em.destroy("timer", &form.part("hold"))?;
                }
                form.close_menu(em)?;
                // Nobody says when the pointer leaves what isn't there any more.
                (form.is_open, form.is_pressed) = (false, false);
                (form.hover, form.room) = (None, None);
                form.native = widget;
                form.draw_again(em)?;
                form.set_sweep(em, has_swept)?;
            }
            Ok(())
        })
    }
}
