//! Windows that only look like some: `window-sample`. Whoever shows what a theme or a setting looks like puts them into its
//! own views. They have the same frame as all others, but nobody can use them.

use byo::tree::{ObjectState, PropValue};
use byo_kit::app_menu::MenuTitle;

use super::*;
use crate::controls::Opening;
use crate::window::{id_prefix, length};

pub const KIND: &str = "window-sample";

/// What a sample can have that is different from what the `appearance` says
const OWN: [&str; 3] = ["window-buttons", "menu-bar", "menu-bar-style"];

pub struct Sample {
    id: String,
    props: Vec<Prop>,
    frame: Window,
    /// The parts as they were drawn last, in case the theme wants others
    built: Vec<&'static str>,
}

impl Sample {
    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.frame.prefix)
    }

    /// Its size is that with the frame.
    fn read(&mut self, look: Look, icon: Option<String>) {
        let of = |name| prop(&self.props, name).unwrap_or_default().to_owned();
        let side = |name| number(&self.props, name).filter(|n| n.is_finite() && *n > 0.0);
        let menus = of("menus");
        let menus = menus.lines().filter(|l| !l.is_empty()).enumerate();
        let menus = menus.map(|(n, label)| MenuTitle {
            id: n.to_string(),
            label: label.to_owned(),
            is_app: false,
            standard: String::new(),
        });
        let frame = &mut self.frame;
        frame.title = of("title");
        frame.active = flag(&self.props, "active");
        frame.accent = Some(of("accent")).filter(|a| !a.is_empty());
        frame.decorations = match of("decorations").as_str() {
            "overlay" => Decorations::Overlay,
            _ => Decorations::Bar,
        };
        frame.titles.titles = menus.collect();
        frame.app_icon = icon.filter(|_| look.has_icons());
        // It is there at once, and doesn't go anywhere.
        frame.look = Look {
            opening: Opening::None,
            says_device: false,
            ..look
        };
        let (left, above, below) = match frame.has_frame() {
            true => (look.frame().0, look.frame().1, look.frame_bottom()),
            false => (0.0, 0.0, 0.0),
        };
        frame.at = Point { x: left, y: above };
        frame.shown_at = frame.at;
        let (width, height) = (side("width"), side("height"));
        frame.size.w = (width.unwrap_or(400.0) - 2.0 * left).max(1.0);
        // The title bar depends on how wide it is.
        let bar = frame.bar();
        frame.size.h = (height.unwrap_or(300.0) - above - below - bar).max(1.0);
    }

    fn around(&self) -> Vec<Prop> {
        let is_placed = ["left", "top"]
            .iter()
            .any(|n| prop(&self.props, n).is_some());
        let place = if is_placed { "absolute" } else { "relative" };
        let class = format!("{place} shrink-0 pointer-events-none");
        let mut props = vec![Prop::val("class", class)];
        for name in ["left", "top", "width", "height"] {
            props.extend(number(&self.props, name).map(|n| length(name, n)));
        }
        props
    }
}

impl Daemon {
    fn look_of_sample(&self, props: &[Prop]) -> Look {
        let all = self.others.objects_of_type("appearance").into_iter();
        let appearance = all.min_by(|a, b| a.id.cmp(&b.id));
        let own = OWN.iter().filter_map(|n| Some((*n, prop(props, n)?)));
        let mut mixed: Option<ObjectState> = appearance.cloned();
        for (name, value) in own {
            if let Some(mixed) = &mut mixed {
                mixed
                    .props
                    .insert(name.to_owned(), PropValue::Str(value.to_owned()));
            }
        }
        Look {
            dock: self.look.dock,
            ..Look::read(mixed.as_ref(), self.is_right)
        }
    }

    fn icon_for_sample(&self, props: &[Prop]) -> Option<String> {
        let wanted = prop(props, "app-id")?;
        let all = self.others.objects_of_type("application").into_iter();
        let mut icons = all.filter(|a| text(a, "app-id") == wanted);
        let icon = text(icons.next()?, "icon");
        (!icon.is_empty()).then(|| icon.to_owned())
    }

    pub fn expand_sample(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        self.close_sample(id);
        let mut frame = Window::new(id);
        // No window has a prefix like this.
        frame.prefix = format!("sample_{}", id_prefix(id));
        let mut sample = Sample {
            id: id.to_owned(),
            props: props.to_vec(),
            frame,
            built: Vec::new(),
        };
        sample.read(self.look_of_sample(props), self.icon_for_sample(props));
        sample.built = sample.frame.built();
        Emitter::new(&mut self.out).frame(|em| {
            em.expanded_with(seq, |em| {
                em.upsert_with("view", &sample.part("around"), &sample.around(), |em| {
                    sample.frame.expand(em)
                })
            })
        })?;
        self.samples.push(sample);
        Ok(())
    }

    pub fn close_sample(&mut self, id: &str) {
        self.samples.retain(|s| s.id != id);
    }

    /// Give them the frame that windows have now.
    pub fn draw_samples(&mut self) -> io::Result<()> {
        for i in 0..self.samples.len() {
            let props = self.samples[i].props.clone();
            let (look, icon) = (self.look_of_sample(&props), self.icon_for_sample(&props));
            let sample = &mut self.samples[i];
            let old = (sample.frame.look, sample.frame.app_icon.clone());
            sample.read(look, icon);
            if old == (sample.frame.look, sample.frame.app_icon.clone()) {
                continue;
            }
            let parts = std::mem::replace(&mut sample.built, sample.frame.built());
            let size = [length("width", sample.frame.size.w)];
            Emitter::new(&mut self.out).frame(|em| {
                sample.frame.build_again(em, &parts)?;
                em.patch("view", &sample.part("root"), &size)
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
impl Daemon {
    pub fn samples_look(&self) -> Vec<Look> {
        self.samples.iter().map(|s| s.frame.look).collect()
    }
}
