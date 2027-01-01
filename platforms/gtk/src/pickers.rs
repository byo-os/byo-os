//! Dialogs for colors and fonts, for those in “Dialogs” of `platforms/WIDGETS.md`: a `GtkColorDialog` and a `GtkFontDialog`. They only say
//! something at the end, so none of them stays open while people work in the window.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use byo_compositor::engine::{Dialog, NodeId};
use byo_host_gtk::props::Props;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};

use crate::dialogs::tell;
use crate::window::Window;

/// What programs call the font of the system in which all letters are as wide as each other
const MONOSPACE: &str = "monospace";

type Chosen = Vec<(String, String)>;

pub struct Picker {
    id: NodeId,
    props: BTreeMap<String, String>,
    /// Closes it.
    cancel: gio::Cancellable,
    is_over: Cell<bool>,
    /// What is chosen in it is asked from this, so it has to stay.
    dialog: RefCell<Option<glib::Object>>,
}

pub fn is_picker(kind: &str) -> bool {
    matches!(kind, "color" | "font")
}

impl Picker {
    pub fn open(wanted: &Dialog, window: Option<&Window>) -> Rc<Self> {
        let new = Rc::new(Self {
            id: wanted.id,
            props: wanted.props.clone(),
            cancel: gio::Cancellable::new(),
            is_over: Cell::default(),
            dialog: RefCell::default(),
        });
        let parent = window.map(|w| &w.window);
        let props = Props(&new.props);
        let (own, cancel) = (new.clone(), Some(&new.cancel));
        let dialog: glib::Object = if wanted.kind == "color" {
            let dialog = gtk::ColorDialog::builder()
                .title(props.text("title"))
                .with_alpha(props.has("alpha"))
                .build();
            let color = gdk::RGBA::parse(props.text("value")).ok();
            dialog.choose_rgba(parent, color.as_ref(), cancel, move |color| {
                own.answered(color.map(|c| vec![("value".to_owned(), hex(c))]));
            });
            dialog.upcast()
        } else {
            let dialog = gtk::FontDialog::builder()
                .title(props.text("title"))
                .build();
            if props.has("only-monospaced") {
                dialog.set_filter(Some(&monospaced()));
            }
            if props.has("only-family") {
                let name = real_family(props.text("family"));
                let all = context().list_families();
                let family = all.iter().find(|f| f.name() == name.as_str());
                dialog.choose_family(parent, family, cancel, move |family| {
                    let family = family.map(|f| f.name().to_string());
                    own.answered(family.map(|f| vec![own.family(f)]));
                });
            } else {
                let font = font_of(props);
                dialog.choose_font(parent, Some(&font), cancel, move |font| {
                    own.answered(font.map(|f| own.font(&f)));
                });
            }
            dialog.upcast()
        };
        new.dialog.replace(Some(dialog));
        new
    }

    /// Whether it is still open, and already shows this
    pub fn shows(&self, dialog: &Dialog) -> bool {
        !self.is_over.get() && self.props == dialog.props
    }

    fn answered(&self, chosen: Result<Chosen, glib::Error>) {
        if self.is_over.replace(true) {
            return;
        }
        match chosen {
            Ok(props) => tell(self.id, "select", props),
            Err(e) => {
                if !e.matches(gtk::DialogError::Dismissed) {
                    eprintln!("byo-host-gtk: can't choose that: {e}");
                }
                tell(self.id, "close", Vec::new());
            }
        }
    }

    /// The engine doesn't have it any more.
    pub fn end(&self) {
        if !self.is_over.replace(true) {
            self.cancel.cancel();
        }
    }

    fn family(&self, family: String) -> (String, String) {
        // It may still be the one without a name, and only the size is another one.
        let said = Props(&self.props).text("family");
        let all = [said, "", MONOSPACE];
        let same = all.into_iter().find(|name| real_family(name) == family);
        ("family".to_owned(), same.map_or(family, str::to_owned))
    }

    fn font(&self, font: &pango::FontDescription) -> Chosen {
        let family = font.family().unwrap_or_default().to_string();
        let weight = glib::translate::IntoGlib::into_glib(font.weight());
        let mut props = vec![
            self.family(family),
            (
                "size".to_owned(),
                (f64::from(font.size()) / f64::from(pango::SCALE)).to_string(),
            ),
            ("weight".to_owned(), weight.to_string()),
        ];
        if font.style() != pango::Style::Normal {
            props.push(("italic".to_owned(), "true".to_owned()));
        }
        let stretch = STRETCHES.iter().find(|(s, _)| *s == font.stretch());
        if let Some((_, percent)) = stretch.filter(|(_, percent)| *percent != 100.0) {
            props.push(("stretch".to_owned(), percent.to_string()));
        }
        props
    }
}

/// How wide these are, in percent
const STRETCHES: [(pango::Stretch, f64); 9] = [
    (pango::Stretch::UltraCondensed, 50.0),
    (pango::Stretch::ExtraCondensed, 62.5),
    (pango::Stretch::Condensed, 75.0),
    (pango::Stretch::SemiCondensed, 87.5),
    (pango::Stretch::Normal, 100.0),
    (pango::Stretch::SemiExpanded, 112.5),
    (pango::Stretch::Expanded, 125.0),
    (pango::Stretch::ExtraExpanded, 150.0),
    (pango::Stretch::UltraExpanded, 200.0),
];

fn hex(color: gdk::RGBA) -> String {
    let parts = [color.red(), color.green(), color.blue(), color.alpha()];
    let [r, g, b, a] = parts.map(|p| (p * 255.0).round() as u8);
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

/// The fonts of the system have no names of their own here.
fn real_family(said: &str) -> String {
    if !said.is_empty() && said != MONOSPACE {
        return said.to_owned();
    }
    let context = context();
    let wanted = match said {
        "" => context.font_description(),
        _ => Some(pango::FontDescription::from_string("Monospace")),
    };
    // It can also be a name that stands for another font.
    let font = wanted.and_then(|f| context.load_font(&f));
    let family = font.and_then(|f| Some(f.describe().family()?.to_string()));
    family.unwrap_or_else(|| "Sans".to_owned())
}

fn context() -> pango::Context {
    gtk::Label::new(None).pango_context()
}

fn font_of(props: Props) -> pango::FontDescription {
    let number = |name| props.text(name).parse::<f64>().ok().filter(|n| *n > 0.0);
    let mut font = pango::FontDescription::new();
    font.set_family(&real_family(props.text("family")));
    font.set_size((number("size").unwrap_or(14.0) * f64::from(pango::SCALE)).round() as i32);
    let weight = number("weight").unwrap_or(400.0).clamp(100.0, 1000.0) as i32;
    // SAFETY: it is any number in this range.
    font.set_weight(unsafe { glib::translate::from_glib(weight) });
    if props.has("italic") {
        font.set_style(pango::Style::Italic);
    }
    let wanted = number("stretch").unwrap_or(100.0);
    let distance = |percent: f64| (percent - wanted).abs();
    let closest = STRETCHES
        .iter()
        .min_by(|(_, a), (_, b)| distance(*a).total_cmp(&distance(*b)));
    font.set_stretch(closest.map_or(pango::Stretch::Normal, |(s, _)| *s));
    font
}

fn monospaced() -> gtk::CustomFilter {
    gtk::CustomFilter::new(|item| {
        let family = item.downcast_ref::<pango::FontFamily>().cloned();
        let face = || item.downcast_ref::<pango::FontFace>()?.family().into();
        family.or_else(face).is_some_and(|f| f.is_monospace())
    })
}
