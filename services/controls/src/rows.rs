//! What settings are made of: `form-group`, a box with a title, and `form-row`, which says what a control
//! in it is about. See `CONTROLS.md`.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::localized::second::{self, Kind};

use crate::bars::{Em, Out};
use crate::forms::{class, frame, text};
use crate::reorder::Held;
use crate::state::expansion_prefix;

const GROUP: &str = "form-group";
const ROW: &str = "form-row";

/// The part of a row that changes a switch or a checkbox in it
const WHAT: &str = "what";

pub struct Piece {
    pub is_group: bool,
    /// Without a box, lines and most of the space, also for the rows in it
    pub is_plain: bool,
    pub prefix: String,
    pub props: HashMap<String, String>,
}

/// A part whose look depends on the theme, and its classes
type Look = (&'static str, String);

#[derive(Default)]
pub struct Rows {
    pub pieces: HashMap<String, Piece>,
    /// By the start of the IDs of their parts
    pub prefixes: HashMap<String, String>,
    /// Of rows that can change places
    pub heights: HashMap<String, f64>,
    pub held: Option<Held>,
    /// Whether the title is in the line around a group, and the rows are close together
    is_etched: bool,
}

/// From how much space on the content of a row is next to its label
#[derive(Clone, Copy)]
enum Beside {
    Never,
    From(&'static str),
}

impl Piece {
    pub fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    pub fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    pub fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn hidden(&self) -> &'static str {
        match self.is("hidden") {
            true => "hidden",
            false => "",
        }
    }

    // -- Groups ------------------------------------------------------------------------------

    /// All parts are always there, so that only their classes change if the theme does.
    fn group_looks(&self, is_etched: bool) -> Vec<Look> {
        let has_title = !self.get("title").is_empty();
        let has_note = !self.get("note").is_empty();
        let shown = |is_shown: bool, look: &str| match is_shown {
            true => look.to_owned(),
            false => "hidden".to_owned(),
        };
        let is_etched = is_etched && !self.is_plain;
        let space = if is_etched { "" } else { "gap-stack" };
        let root = format!(
            "relative w-full shrink-0 flex flex-col {space} {} {}",
            self.get("class"),
            self.hidden()
        );
        let head = match is_etched {
            // It is drawn after the box, over its line, which must not go through it.
            true => shown(
                has_title,
                "absolute order-1 start-2 top-0 h-5 px-1 flex flex-row items-center bg-surface",
            ),
            false => shown(
                has_title || has_note,
                match second::is_on() {
                    true => {
                        "self-start max-w-full flex flex-row flex-wrap items-center gap-x-2 skin-form-group-head"
                    }
                    false => "self-start max-w-full flex flex-col gap-0.5 skin-form-group-head",
                },
            ),
        };
        // So the line is in the middle of the title.
        let down = match is_etched && has_title {
            true => "mt-[9px]",
            false => "",
        };
        // Each row has a line above it. That of the first one that is seen is cut off here.
        let up = if is_etched || self.is_plain {
            ""
        } else {
            "-mt-px"
        };
        let skin = if self.is_plain { "" } else { "skin-form-group" };
        let column = "w-full shrink-0 flex flex-col";
        vec![
            ("root", root),
            ("head", head),
            ("about", shown(has_note && !is_etched, "w-full flex")),
            ("box", format!("{column} {down} {skin}")),
            ("inside", shown(has_note && is_etched, "w-full flex pb-1")),
            ("clip", format!("{column} overflow-y-clip")),
            ("rows", format!("{column} {up}")),
            ("foot", shown(!self.get("footer").is_empty(), "w-full flex")),
        ]
    }

    fn draw_group(&self, em: &mut Em, is_etched: bool) -> io::Result<()> {
        let looks: HashMap<_, _> = self.group_looks(is_etched).into_iter().collect();
        let look = |name: &str| [class(looks.get(name).map_or("", String::as_str))];
        let title = self.get("title");
        let note = |em: &mut Em, name: &str| match self.get("note") {
            "" => Ok(()),
            note => {
                let look = "text-xs skin-form-group-note";
                text(em, &self.part(&format!("{name}-note")), note, look)
            }
        };
        let mut root = look("root").to_vec();
        if !title.is_empty() {
            root.push(Prop::val("aria-label", title.to_owned()));
        }
        em.upsert_with("view", &self.part("root"), &root, |em| {
            em.upsert_with("view", &self.part("head"), &look("head"), |em| {
                if !title.is_empty() {
                    let look = "text-sm skin-form-group-title";
                    text(em, &self.part("title"), title, look)?;
                    if second::is_on() {
                        draw_second(
                            em,
                            &self.part("second"),
                            Kind::Group,
                            self.get("second"),
                            title,
                        )?;
                    }
                }
                em.upsert_with("view", &self.part("about"), &look("about"), |em| {
                    note(em, "about")
                })
            })?;
            em.upsert_with("view", &self.part("box"), &look("box"), |em| {
                em.upsert_with("view", &self.part("inside"), &look("inside"), |em| {
                    note(em, "inside")
                })?;
                em.upsert_with("view", &self.part("clip"), &look("clip"), |em| {
                    let mut rows = look("rows").to_vec();
                    rows.extend(self.group_events());
                    em.upsert_with("view", &self.part("rows"), &rows, |em| {
                        em.slot_push("_")?;
                        em.pop()
                    })
                })
            })?;
            em.upsert_with("view", &self.part("foot"), &look("foot"), |em| {
                match self.get("footer") {
                    "" => Ok(()),
                    footer => {
                        let look = "text-xs skin-form-group-note";
                        text(em, &self.part("foot-text"), footer, look)
                    }
                }
            })
        })
    }

    // -- Rows --------------------------------------------------------------------------------

    fn line(&self, is_etched: bool) -> String {
        match is_etched || self.is_plain {
            true => "hidden".to_owned(),
            // The first one is only cut off right if it is as high as that, so the theme can't change it.
            false => "w-full skin-form-separator h-px shrink-0".to_owned(),
        }
    }

    fn beside(&self) -> Beside {
        match self.props.get("stacked").map(String::as_str) {
            Some("auto") => Beside::From("md"),
            Some("false") | None => Beside::From("2xs"),
            Some(_) => Beside::Never,
        }
    }

    /// The classes of the row, and of the label in it
    fn row_looks(&self) -> (String, String) {
        let (mut row, what) = self.looks_beside();
        if self.is("movable") {
            // For the grip
            row += if self.is_plain { " pe-8" } else { " pe-10" };
        }
        (row, what)
    }

    fn looks_beside(&self) -> (String, String) {
        let column = "relative w-full flex flex-col";
        let skin = match self.is_plain {
            true => "py-1 gap-2",
            false => "skin-form-row",
        };
        if self.get("label").is_empty() {
            let row = format!("{column} justify-center {skin}");
            return (row, String::new());
        }
        let what = "w-full flex flex-row items-center gap-3";
        match self.beside() {
            Beside::Never => (format!("{column} {skin} gap-2"), what.to_owned()),
            Beside::From(width) => (
                format!(
                    "{column} phone:@{width}:flex-wrap @{width}:flex-row @{width}:items-center {skin} \
                     @max-{width}:gap-2"
                ),
                // Something wide next to it leaves enough for a word or two. On a phone, it goes below the label
                // instead.
                format!(
                    "{what} @{width}:w-auto @{width}:flex-1 @{width}:min-w-24 \
                     phone:@{width}:min-w-2/5"
                ),
            ),
        }
    }

    fn draw_label(&self, em: &mut Em, look: String) -> io::Result<()> {
        let is_disabled = self.is("disabled");
        let mut what = vec![class(look)];
        if !is_disabled {
            what.push(Prop::val("events", "click"));
            // The control itself is what one gets to without a pointer.
            what.push(Prop::val("focusable", "never"));
        }
        let (faint, faint_icon) = match is_disabled {
            true => ("skin-control-label-disabled", "opacity-50"),
            false => ("", ""),
        };
        em.upsert_with("view", &self.part(WHAT), &what, |em| {
            if !self.get("icon").is_empty() {
                let icon = [
                    Prop::val("name", self.get("icon").to_owned()),
                    Prop::val("size", "24"),
                    class(format!("flex-none pointer-events-none {faint_icon}")),
                ];
                em.upsert("icon", &self.part("icon"), &icon)?;
            }
            let look = [class("flex-1 min-w-0 flex flex-col")];
            em.upsert_with("view", &self.part("texts"), &look, |em| {
                let look = format!("text-sm skin-form-label {faint}");
                text(em, &self.part("label"), self.get("label"), &look)?;
                if second::is_on() {
                    let (own, label) = (self.get("second"), self.get("label"));
                    draw_second(em, &self.part("second"), Kind::Label, own, label)?;
                }
                match self.get("note") {
                    "" => Ok(()),
                    note => {
                        let look = format!("text-xs skin-form-note {faint}");
                        text(em, &self.part("note"), note, &look)
                    }
                }
            })
        })
    }

    /// The label in the second language, below the other one, in a row that is there already
    fn draw_second(&self, em: &mut Em) -> io::Result<()> {
        let note = self.part("note");
        em.patch_with("view", &self.part("texts"), &[], |em| {
            let (own, label) = (self.get("second"), self.get("label"));
            draw_second(em, &self.part("second"), Kind::Label, own, label)?;
            match self.get("note") {
                "" => Ok(()),
                _ => em.patch("text", &note, &[]),
            }
        })
    }

    pub fn root_look(&self, is_held: bool) -> String {
        format!(
            "relative w-full shrink-0 flex flex-col {} {} {}",
            self.get("class"),
            self.hidden(),
            if is_held { "skin-form-row-held" } else { "" }
        )
    }

    /// `root` is what it looks like as a whole, and where it is.
    fn draw_row(&self, em: &mut Em, is_etched: bool, root: Vec<Prop>) -> io::Result<()> {
        let label = self.get("label");
        let mut root = root;
        root.extend(self.row_events());
        if !label.is_empty() {
            root.push(Prop::val("aria-label", label.to_owned()));
        }
        let (row, what) = self.row_looks();
        em.upsert_with("view", &self.part("root"), &root, |em| {
            em.upsert("view", &self.part("line"), &[class(self.line(is_etched))])?;
            em.upsert_with("view", &self.part("row"), &[class(row)], |em| {
                if !label.is_empty() {
                    self.draw_label(em, what)?;
                }
                em.slot_push("_")?;
                em.pop()
            })?;
            self.draw_grip(em)
        })
    }

    /// What a row is in has turned out to be plain, or not.
    fn patch_row(&self, em: &mut Em, is_etched: bool) -> io::Result<()> {
        self.patch(em, is_etched)?;
        let (row, what) = self.row_looks();
        em.patch("view", &self.part("row"), &[class(row)])?;
        match self.get("label") {
            "" => Ok(()),
            _ => em.patch("view", &self.part(WHAT), &[class(what)]),
        }
    }

    /// The theme has changed. There are no slots outside of an expansion, so nothing is drawn again.
    fn patch(&self, em: &mut Em, is_etched: bool) -> io::Result<()> {
        let looks = match self.is_group {
            true => self.group_looks(is_etched),
            false => vec![("line", self.line(is_etched))],
        };
        looks
            .into_iter()
            .try_for_each(|(part, look)| em.patch("view", &self.part(part), &[class(look)]))
    }
}

/// A label in the second language, where the theme has one. It is there without one, too, for when that changes.
pub fn draw_second<W: io::Write>(
    em: &mut Emitter<W>,
    id: &str,
    kind: Kind,
    own: &str,
    label: &str,
) -> io::Result<()> {
    let skins = match kind {
        Kind::Group => "skin-second-label skin-second-title",
        _ => "skin-second-label",
    };
    draw_second_in(em, id, kind, own, label, skins)
}

/// The same with colors of its own
pub fn draw_second_in<W: io::Write>(
    em: &mut Emitter<W>,
    id: &str,
    kind: Kind,
    own: &str,
    label: &str,
    skins: &str,
) -> io::Result<()> {
    let found = second::of(kind, own, label);
    let (content, shown) = match &found {
        Some(second) => (second.text, &*second.size),
        None => ("", "hidden"),
    };
    let space = match kind {
        // In a sidebar, it is the one that is cut off if there isn't enough space for both.
        Kind::Sidebar => "min-w-0 truncate",
        Kind::Button | Kind::LargeButton => "relative whitespace-nowrap",
        _ => "whitespace-nowrap",
    };
    let look = format!("{space} pointer-events-none {skins} {shown}");
    let mut props = vec![Prop::val("content", content), class(look)];
    props.extend(found.map(|s| Prop::val("lang", s.language)));
    em.upsert("text", id, &props)
}

impl Rows {
    pub fn is_ours(kind: &str) -> bool {
        matches!(kind, GROUP | ROW)
    }

    pub fn expand(
        &mut self,
        out: Out,
        seq: u64,
        id: &str,
        props: HashMap<String, String>,
    ) -> io::Result<()> {
        let is_plain =
            |props: &HashMap<_, String>| props.get("plain").is_some_and(|v| v != "false");
        let group = props.get("in").and_then(|id| self.pieces.get(id));
        let piece = Piece {
            is_group: props.get("kind").is_some_and(|k| k == GROUP),
            is_plain: is_plain(&props) || group.is_some_and(|g| g.is_plain),
            prefix: expansion_prefix(id),
            props,
        };
        let order = |p: &Piece| p.props.get("order").cloned();
        let was = self.pieces.get(id).and_then(order);
        let is_new_order = piece.is_group && was != order(&piece);
        if is_new_order || !self.pieces.contains_key(id) {
            // What was measured isn't right any more.
            self.let_go_in(id, piece.get("in"));
        }
        // Rows can come before the group that they are in.
        let mut others = Vec::new();
        if piece.is_group {
            for (row, other) in &mut self.pieces {
                if other.get("in") == id && other.is_plain != piece.is_plain {
                    other.is_plain = piece.is_plain;
                    others.push(row.clone());
                }
            }
            others.sort();
        }
        self.prefixes.insert(piece.prefix.clone(), id.to_owned());
        self.pieces.insert(id.to_owned(), piece);
        let piece = &self.pieces[id];
        let is_etched = self.is_etched;
        frame(out, |em| {
            em.expanded_with(seq, |em| match piece.is_group {
                true => piece.draw_group(em, is_etched),
                false => {
                    let mut root = vec![class(piece.root_look(self.is_held(id)))];
                    let place = self.place(id).into_iter();
                    root.extend(place.filter(|p| !matches!(p, Prop::Remove { .. })));
                    piece.draw_row(em, is_etched, root)
                }
            })?;
            for row in &others {
                self.pieces[row].patch_row(em, is_etched)?;
            }
            match is_new_order {
                true => self.arrange(em, id),
                false => Ok(()),
            }
        })
    }

    /// What the theme says about groups
    pub fn set_etched(&mut self, out: Out, is_etched: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.is_etched, is_etched) == is_etched {
            return Ok(());
        }
        let mut pieces = self.pieces.values();
        frame(out, |em| pieces.try_for_each(|p| p.patch(em, is_etched)))
    }

    /// Titles have another second language now, or none.
    pub fn show_second(&mut self, out: Out) -> io::Result<()> {
        let is_etched = self.is_etched;
        let mut pieces = self.pieces.values();
        frame(out, |em| {
            pieces.try_for_each(|p| {
                if !p.is_group {
                    return match (p.get("label"), second::is_on()) {
                        ("", _) => Ok(()),
                        (_, true) => p.draw_second(em),
                        (_, false) => em.destroy("text", &p.part("second")),
                    };
                }
                p.patch(em, is_etched)?;
                match (p.get("title"), second::is_on()) {
                    ("", _) => Ok(()),
                    (title, true) => em.patch_with("view", &p.part("head"), &[], |em| {
                        draw_second(em, &p.part("second"), Kind::Group, p.get("second"), title)
                    }),
                    (_, false) => em.destroy("text", &p.part("second")),
                }
            })
        })
    }

    /// The label of a row, for the control in it
    pub fn label_of(&self, id: &str) -> Option<&str> {
        let row = self.pieces.get(id).filter(|p| !p.is_group)?;
        Some(row.get("label")).filter(|l| !l.is_empty())
    }

    /// The row whose label an object is
    pub fn row_of(&self, part: &str) -> Option<&str> {
        let part = part.rsplit(':').next().unwrap_or(part);
        let prefix = part.strip_suffix(WHAT)?.strip_suffix('-')?;
        let id = self.prefixes.get(prefix)?;
        self.pieces.get(id).filter(|p| !p.is_group)?;
        Some(id)
    }

    /// Returns whether it was one of ours.
    pub fn destroy(&mut self, id: &str) -> bool {
        let Some(piece) = self.pieces.remove(id) else {
            return false;
        };
        self.prefixes.remove(&piece.prefix);
        self.heights.remove(id);
        self.let_go_in(id, piece.get("in"));
        true
    }

    /// Something about a group has changed: about itself, or a row in it.
    fn let_go_in(&mut self, id: &str, group: &str) {
        self.held.take_if(|h| h.is_in(id) || h.is_in(group));
    }
}
