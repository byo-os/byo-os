//! Windows of apps that run on another computer: a badge with its name next to the title, and what one can do if the
//! connection is lost. `byo-remote` says how it is, in `remote-app` objects.
//!
//! The badge is ours, and not the app's, so no app can go without it or have the name of another computer there.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::objects::{Object, is, text};
use byo_kit::page::cut;
use byo_kit::{tr, trc};

use crate::Daemon;
use crate::window::{Mode, Window, length};

/// The type that this is about
pub const KIND: &str = "remote-app";
/// What the names of processes begin with that stand for such an app
const CLIENT: &str = "app-remote_";

/// How high the badge is, and how much of a name is in it
const HEIGHT: f64 = 18.0;
const LETTERS: usize = 16;
/// The space around it
const GAP: f64 = 6.0;

/// Our buttons, and what they are for `byo-remote`
const BUTTONS: [(&str, &str); 3] = [
    ("reconnect", "reconnect"),
    ("endremote", "end"),
    ("reopen", "reopen"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    On,
    Lost,
    /// It doesn't run there any more.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Remote {
    object: String,
    /// What people call the computer
    computer: String,
    state: State,
    is_trying: bool,
    /// The app goes on there while the connection is lost.
    can_wait: bool,
}

impl Remote {
    fn read(object: &Object) -> Self {
        Self {
            object: object.id.clone(),
            computer: text(object, "name").to_owned(),
            state: match text(object, "state") {
                "lost" => State::Lost,
                "gone" => State::Gone,
                _ => State::On,
            },
            is_trying: is(object, "trying"),
            can_wait: is(object, "can-wait"),
        }
    }

    fn label(&self) -> String {
        let name = match &*self.computer {
            // Translators: Stands in for the name of another computer
            "" => trc!("computer", "Remote"),
            name => name,
        };
        cut(name, LETTERS)
    }

    /// Letters aren't measured here, so there is a bit too much space rather than too little.
    fn width(&self) -> f64 {
        18.0 + 7.0 * self.label().chars().count() as f64
    }

    /// What is wrong, more about it, and the buttons
    fn trouble(&self) -> Option<(String, &'static str, Vec<(&'static str, &'static str)>)> {
        let name = &self.computer;
        match self.state {
            State::On => None,
            State::Lost => {
                let more = match (self.is_trying, self.can_wait) {
                    (true, _) => tr!("Reconnecting…"),
                    (false, true) => tr!("The app is still running on that computer."),
                    (false, false) => "",
                };
                let buttons = vec![("endremote", tr!("Close")), ("reconnect", tr!("Reconnect"))];
                Some((tr!("Connection to “{name}” lost", name), more, buttons))
            }
            State::Gone => {
                let buttons = vec![("endremote", tr!("Close")), ("reopen", tr!("Open Again"))];
                Some((
                    tr!("The app is no longer running on “{name}”", name),
                    "",
                    buttons,
                ))
            }
        }
    }
}

impl Window {
    /// The badge is as rare in the full screen as the title bar.
    fn hides_badge(&self) -> bool {
        self.mode == Mode::Fullscreen && !self.has_full_bar() && !self.has_room()
    }

    /// Sheets don't have one, as they are in a window that does.
    fn badge(&self) -> Option<&Remote> {
        self.remote.as_ref().filter(|_| !self.is_sheet())
    }

    /// How much more space the corner with the buttons at the right needs
    pub fn badge_width(&self) -> f64 {
        let badge = self.badge().filter(|_| !self.hides_badge());
        badge.map_or(0.0, |r| r.width() + 2.0 * GAP)
    }

    pub fn draw_badge<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let Some(remote) = self.badge() else {
            return Ok(());
        };
        let (right, height) = (self.right_corner(), self.around_buttons());
        let top = ((height - HEIGHT) / 2.0).floor() - self.moved().1;
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let hidden = if self.hides_badge() { "hidden" } else { "" };
        let class = format!(
            "absolute dir-auto flex-row items-center justify-center rounded-full bg-accent overflow-hidden \
             pointer-events-none {hidden}{}",
            self.push_buttons_class()
        );
        let props = [
            Prop::val("class", class),
            // It is above whatever the app has there.
            Prop::val("order", "1"),
            length("end", right.max(GAP)),
            length("top", if height > 0.0 { top.max(0.0) } else { GAP }),
            length("width", remote.width()),
            length("height", HEIGHT),
        ];
        em.upsert_with("view", &part("badge"), &props, |em| {
            let props = [
                Prop::val("content", remote.label()),
                Prop::val(
                    "class",
                    "text-xs font-medium text-on-accent whitespace-nowrap",
                ),
            ];
            em.upsert("text", &part("badgename"), &props)
        })
    }

    /// The badge of a window without a place for our buttons, and what covers its content if there is no connection
    pub fn draw_remote<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.controls_in().is_none() {
            self.draw_badge(em)?;
        }
        let trouble = self.remote.as_ref().and_then(Remote::trouble);
        let Some((title, more, buttons)) = trouble.filter(|_| !self.is_sheet()) else {
            return Ok(());
        };
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let props = [
            Prop::val(
                "class",
                "absolute left-0 right-0 bottom-0 dir-auto flex-col items-center justify-center gap-2 p-4 bg-surface/90 \
                 overflow-hidden",
            ),
            Prop::val("order", "1"),
            // The window can still be moved and closed as always.
            length("top", self.pushed() + self.bar().max(self.toolbar())),
            Prop::val("pointer-events", "auto"),
        ];
        em.upsert_with("view", &part("lost"), &props, |em| {
            let text = |content: &str, class: &str| {
                [
                    Prop::val("content", content.to_owned()),
                    Prop::val("class", class.to_owned()),
                ]
            };
            let class = "text-sm font-semibold text-fg text-center";
            em.upsert("text", &part("losttitle"), &text(&title, class))?;
            let class = "text-sm text-fg-muted text-center";
            em.upsert("text", &part("lostmore"), &text(more, class))?;
            let row = [Prop::val("class", "flex-row items-center gap-2 mt-2")];
            em.upsert_with("view", &part("lostrow"), &row, |em| {
                for (name, label) in &buttons {
                    let mut props = vec![Prop::val("label", *label)];
                    if *name != "endremote" {
                        props.push(Prop::val("variant", "primary"));
                    }
                    em.upsert("button", &part(name), &props)?;
                }
                Ok(())
            })
        })
    }
}

impl Daemon {
    /// How it is with the app of a window, if that is on another computer
    pub fn remote_of(&self, id: &str) -> Option<Remote> {
        let client = id.split_once(':').map_or("", |(client, _)| client);
        if !client.starts_with(CLIENT) {
            return None;
        }
        let all = self.others.objects_of_type(KIND);
        let own = all.into_iter().find(|o| text(o, "process") == client);
        if let Some(own) = own {
            return Some(Remote::read(own));
        }
        // `byo-remote` may just be starting again. It doesn't become an app of this computer by that.
        let old = self.windows.get(id).and_then(|w| w.remote.clone());
        let old = old.unwrap_or_default();
        Some(Remote {
            state: State::On,
            ..old
        })
    }

    pub fn read_remotes(&mut self) -> io::Result<()> {
        for id in self.stack.clone() {
            let new = self.remote_of(&id);
            let Some(window) = self.windows.get_mut(&id).filter(|w| w.remote != new) else {
                continue;
            };
            let old = std::mem::replace(&mut window.remote, new);
            let had_trouble = old.is_some_and(|r| r.state != State::On);
            Emitter::new(&mut self.out).frame(|em| {
                if had_trouble {
                    // It has other buttons now, or is gone.
                    em.destroy("view", &format!("{}-lost", window.prefix))?;
                }
                let none: [Prop; 0] = [];
                let root = format!("{}-root", window.prefix);
                em.patch_with("view", &root, &none, |em| window.draw_remote(em))
            })?;
            self.write_position(&id)?;
        }
        Ok(())
    }

    /// `None` if it isn't about one of our buttons
    pub fn remote_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        part: &str,
    ) -> io::Result<Option<bool>> {
        let Some((_, message)) = BUTTONS.iter().find(|(name, _)| *name == part) else {
            return Ok(None);
        };
        let object = self.windows.get(id).and_then(|w| w.remote.as_ref());
        let object = object.map(|r| r.object.clone()).filter(|o| !o.is_empty());
        let (Some(object), EventKind::Press) = (object, kind) else {
            return Ok(Some(false));
        };
        let none: [Prop; 0] = [];
        Emitter::new(&mut self.out).frame(|em| em.message(message, &object, &none))?;
        Ok(Some(true))
    }
}
