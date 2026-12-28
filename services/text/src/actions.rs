//! What the standard Edit menu can do with the field that has the focus, see `DESKTOP.md`.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::text_tools::Can;

use crate::verb::{STANDARD, Verb};
use crate::{Daemon, prop};

/// An `app-actions` object
pub struct Actions {
    id: String,
    field: String,
    seat: String,
    props: Vec<Prop>,
}

impl Daemon {
    /// What can be done with a field, and what can't be now, in the order of the menu.
    fn standards(&mut self, id: &str, seat: &str) -> Vec<Prop> {
        let can_paste = self.clipboards.contains_key(&(seat.to_owned(), false));
        let field = self.fields.get_mut(id).expect("it was looked up");
        let is_secret = field.is_secret();
        let can_change = !field.editor.is_read_only && !field.has_flag("disabled");
        let has_text = !field.editor.text().is_empty();
        let has_selected = !field.editor.seat(seat).range().is_empty();
        let (can_undo, can_redo) = field.editor.history(seat);
        let is_over = field.person(seat).is_over;
        let can = |verb| match verb {
            Verb::Undo => can_change && can_undo,
            Verb::Redo => can_change && can_redo,
            Verb::Cut => can_change && has_selected && !is_secret,
            Verb::Copy => has_selected && !is_secret,
            Verb::Paste | Verb::PastePlain => can_change && can_paste,
            Verb::Delete { .. } => can_change && has_selected,
            _ => has_text,
        };
        let [on, off] = self.helpers.standards(Can {
            speak: has_text && !is_secret,
            has_selected,
            dictate: can_change && !is_secret,
        });
        let list = |wanted: bool| {
            let names = STANDARD.iter().filter(|(_, verb)| can(*verb) == wanted);
            let more = if wanted { &on } else { &off };
            let names = names.map(|(name, _)| *name).chain(more.iter().copied());
            names.collect::<Vec<_>>().join(" ")
        };
        let mut props = vec![Prop::val("for", id)];
        for (name, value) in [("names", list(true)), ("disabled", list(false))] {
            if !value.is_empty() {
                props.push(Prop::val(name, value));
            }
        }
        props.push(Prop::val("seat", seat));
        if is_over {
            props.push(Prop::flag("over"));
        }
        props
    }

    /// Have an object for each field that a seat is in, for whoever has the menus.
    pub fn tell_actions(&mut self) -> io::Result<()> {
        let fields = self.fields.iter();
        let mut there: Vec<(String, String)> = fields
            .flat_map(|(id, f)| f.seats().iter().map(|s| (id.clone(), s.clone())))
            .collect();
        there.sort();
        let is_there = |a: &Actions| there.iter().any(|(f, s)| *f == a.field && *s == a.seat);
        let before = std::mem::take(&mut self.actions);
        let (kept, gone): (Vec<_>, Vec<_>) = before.into_iter().partition(is_there);
        self.actions = kept;
        let mut changed = Vec::new();
        for (field, seat) in there {
            let props = self.standards(&field, &seat);
            let mut known = self.actions.iter_mut();
            match known.find(|a| a.field == field && a.seat == seat) {
                Some(actions) if actions.props == props => continue,
                Some(actions) => {
                    actions.props.clone_from(&props);
                    changed.push((actions.id.clone(), props));
                }
                None => {
                    let id = format!("actions{}", self.next_actions);
                    self.next_actions += 1;
                    changed.push((id.clone(), props.clone()));
                    self.actions.push(Actions {
                        id,
                        field,
                        seat,
                        props,
                    });
                }
            }
        }
        if gone.is_empty() && changed.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.out).frame(|em| {
            for actions in &gone {
                em.destroy("app-actions", &actions.id)?;
            }
            for (id, props) in &changed {
                em.upsert("app-actions", id, props)?;
            }
            Ok(())
        })
    }

    /// Something was chosen in the menu. Returns whether that could be done.
    ///
    /// Apps may not send this, or they could have something pasted that nobody wanted to give them.
    pub fn choose_action(&mut self, id: &str, props: &[Prop]) -> io::Result<bool> {
        let id = id.split_once(':').map_or(id, |(_, id)| id);
        let name = prop(props, "name").unwrap_or_default();
        let Some(actions) = self.actions.iter().find(|a| a.id == id) else {
            return Ok(false);
        };
        if prop(props, "seat").is_some_and(|s| s != actions.seat) {
            return Ok(false);
        }
        let (field, seat) = (actions.field.clone(), actions.seat.clone());
        let Some((_, verb)) = STANDARD.iter().find(|(n, _)| *n == name) else {
            return self.choose_speech(name, &field, &seat, false);
        };
        let seat = [Prop::val("seat", seat)];
        self.verb(*verb, &field, &seat)?;
        Ok(true)
    }
}
