//! `segmented` and `tabs` on a phone, where their options often don't fit next to each other: a button with a
//! menu of them, like a `select`. It belongs to `forms.rs`.

use std::io;

use byo::protocol::Prop;

use super::{Em, Form, class, text};
use crate::expand::{control_height, control_text};
use crate::phone;

/// How much space there surely is next to each other on a phone
const SPACE: f64 = 340.0;

/// About how wide a letter is, and what is around the label of an option
const LETTER: f64 = 8.2;
const AROUND: f64 = 24.0;

/// Whether options are too wide, which has to be known before anyone has measured them. Otherwise, one would
/// see them become a menu.
fn is_too_wide(options: &[(&str, &str)]) -> bool {
    let width = |(_, label): &(&str, &str)| label.chars().count() as f64 * LETTER + AROUND;
    options.iter().map(width).sum::<f64>() > SPACE
}

impl Form {
    pub(super) fn wants_menu(&self) -> bool {
        phone::is_on()
            && matches!(self.kind.as_str(), "segmented" | "tabs")
            && is_too_wide(&self.options())
    }

    /// The part that is the button
    fn button(&self) -> String {
        self.part(if self.kind == "tabs" { "bar" } else { "root" })
    }

    pub(super) fn draw_menu(&self, em: &mut Em, more: &str) -> io::Result<()> {
        let state = match (self.is("disabled"), self.is_open || self.hover.is_some()) {
            (true, _) => "skin-select-disabled",
            (_, true) => "skin-select-hover",
            _ => "",
        };
        let look = format!(
            "flex-row items-center gap-group {} max-w-full pl-field pr-[5px] skin-select {state} {} {more}",
            control_height(self.get("size")),
            self.ring(),
        );
        let options = self.options();
        let label = self.chosen().and_then(|c| options.get(c));
        em.upsert_with("view", &self.button(), &self.active(look), |em| {
            let look = [class("flex-1 min-w-0 overflow-clip pointer-events-none")];
            em.upsert_with("view", &self.part("choice"), &look, |em| {
                let color = match self.is("disabled") {
                    true => "text-fg-faint",
                    false => "text-fg",
                };
                let size = control_text(self.get("size"));
                let look = format!("{size} truncate skin-select-label {color}");
                text(em, &self.part("chosen"), label.map_or("", |l| l.1), &look)
            })?;
            let look = "w-4 h-4 shrink-0 flex flex-col items-center justify-center \
                        pointer-events-none skin-select-button";
            em.upsert_with("view", &self.part("arrow"), &[class(look)], |em| {
                em.upsert(
                    "view",
                    &self.part("signup"),
                    &[class("skin-select-sign-up")],
                )?;
                let look = match self.is("disabled") {
                    true => "skin-select-sign skin-select-sign-disabled",
                    false => "skin-select-sign",
                };
                em.upsert("view", &self.part("sign"), &[class(look)])
            })
        })
    }

    /// What only one of the two ways to draw it has, once it is the other one
    pub(super) fn drop_other(&self, em: &mut Em) -> io::Result<()> {
        if self.is_menu {
            let count = self.options().len();
            return (0..count)
                .try_for_each(|i| em.destroy("view", &self.part(&format!("option{i}"))));
        }
        em.destroy("view", &self.part("choice"))?;
        em.destroy("view", &self.part("arrow"))?;
        self.close_menu(em)
    }

    pub(super) fn open_menu(&self, em: &mut Em, seat: Option<Prop>) -> io::Result<()> {
        let mut popup = vec![
            Prop::val("at", self.button()),
            Prop::flag("match-width"),
            Prop::flag("choice"),
        ];
        popup.extend(seat);
        em.upsert_with("popup", &self.part("menu"), &popup, |em| {
            for (i, (_, label)) in self.options().iter().enumerate() {
                let mut props = vec![
                    Prop::val("label", (*label).to_owned()),
                    Prop::val("type", "radio"),
                ];
                props.extend((self.chosen() == Some(i)).then(|| Prop::flag("checked")));
                em.upsert("menu-item", &self.part(&format!("pick{i}")), &props)?;
            }
            Ok(())
        })
    }

    pub(super) fn close_menu(&self, em: &mut Em) -> io::Result<()> {
        match self.is_open {
            true => em.destroy("popup", &self.part("menu")),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_ones_become_a_menu() {
        assert!(!is_too_wide(&[("d", "Day"), ("w", "Week"), ("m", "Month")]));
        let long = ["Automatic", "Always Show", "Never Show", "While Scrolling"];
        assert!(is_too_wide(&long.map(|l| (l, l))));
    }
}
