//! The panel with colors of the platform, which an app gets instead of [`Panel`](crate::panel::Panel) if there is one. See “Dialogs” in
//! `platforms/WIDGETS.md`.

use byo::Prop;
use byo_kit::native::Native;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::get;

use crate::color::Color;
use crate::cx::{Answer, Cx, Frame, Item, Owner, Step, Told};
use crate::panel::Panel;
use crate::tone::Tone;
use crate::windows;

const KIND: &str = "native-dialog";

/// Whether it can do all that is needed for such a color.
pub fn has(native: &Native, has_alpha: bool) -> bool {
    native.has_panel("color-dialog") && !(has_alpha && native.has("no-alpha"))
}

pub fn frame(id: String) -> Frame {
    Frame::new(KIND, id)
}

/// What it gets to know. One that isn't modal has to be told.
pub fn props(title: &str, color: Color, has_alpha: bool, parent: Option<&str>) -> Vec<Prop> {
    let mut props = vec![
        val("kind", "color"),
        val("title", title),
        val("value", color.hex()),
    ];
    flag_if(&mut props, "alpha", has_alpha);
    props.extend(parent.map(|p| val("parent", p)));
    props
}

pub struct PlatformPanel {
    number: u64,
    /// The app that it is for
    client: String,
    owner: Option<Owner>,
    tone: Tone,
    frame: Frame,
    is_over: bool,
}

impl PlatformPanel {
    pub fn new(number: u64, client: String) -> Self {
        Self {
            number,
            client,
            owner: None,
            tone: Color::BLACK.into(),
            frame: frame(format!("p{number}{}", windows::PANEL)),
            is_over: false,
        }
    }

    fn redraw(&mut self, cx: &Cx) {
        if let Some(owner) = self.owner.as_ref().filter(|_| !self.is_over) {
            let window = owner.window.as_deref();
            let mut props = props(&owner.title, self.tone.color, owner.has_alpha, window);
            props.push(flag("modeless"));
            cx.page(|page| self.frame.update(props, Vec::new(), page));
        }
    }

    fn close(&mut self, cx: &mut Cx) {
        if self.owner.take().is_some() {
            let id = format!("p{}{}", self.number, windows::PANEL);
            cx.page(|page| page.remove(KIND, &id));
        }
        self.is_over = true;
    }

    /// Someone has closed it, not the app.
    fn dismiss(&self, cx: &mut Cx) {
        if let Some(owner) = &self.owner {
            cx.dismiss(owner);
        }
    }

    fn chosen(&mut self, props: &[Prop], told: Told, cx: &mut Cx) {
        let (Some(color), Some(owner)) = (get(props, "value").and_then(Color::parse), &self.owner)
        else {
            return;
        };
        self.tone = self.tone.with(color);
        cx.groups.insert(owner.group.clone(), self.tone);
        cx.steps.push(Step {
            from: self.number,
            group: owner.group.clone(),
            tone: self.tone,
            told,
            owner: Some(owner.number),
        });
    }
}

impl Item for PlatformPanel {
    /// No app makes it, so nobody asks.
    fn expand(&mut self, _: &[Prop], _: &mut Cx) -> Vec<u8> {
        Vec::new()
    }

    fn owner_changed(&mut self, cx: &mut Cx) {
        if self.is_over {
            return;
        }
        let Some(owner) = cx.panels.get(&self.client).cloned() else {
            self.close(cx);
            cx.have_panels.remove(&self.client);
            return;
        };
        if self.owner.as_ref() == Some(&owner) {
            return;
        }
        if !has(&cx.native, owner.has_alpha) {
            // Ours can do that, and comes instead.
            self.close(cx);
            let client = self.client.clone();
            let begin = move |number| Box::new(Panel::new(number, client)) as Box<dyn Item>;
            cx.begun.push(Box::new(begin));
            cx.have_new_owners = true;
            return;
        }
        if let Some(tone) = cx.groups.get(&owner.group) {
            self.tone = *tone;
        }
        self.owner = Some(owner);
        self.redraw(cx);
    }

    fn event(&mut self, kind: &str, _: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        match kind {
            "input" => self.chosen(props, Told::Input, cx),
            // While someone still drags something, what we say would already be old, and take it back.
            "change" => {
                self.chosen(props, Told::Change, cx);
                self.redraw(cx);
            }
            // It could only be open until then, and has closed already.
            "select" => {
                self.chosen(props, Told::Change, cx);
                self.dismiss(cx);
            }
            "close" => self.dismiss(cx),
            _ => return Answer::No,
        }
        Answer::Yes
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if self.owner.as_ref().is_some_and(|o| o.group == step.group) {
            self.tone = step.tone;
            self.redraw(cx);
        }
    }

    fn is_over(&self) -> bool {
        self.is_over
    }

    fn end(&mut self, _: &mut Cx) {}
}
