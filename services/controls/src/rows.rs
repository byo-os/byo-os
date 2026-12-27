//! What settings are made of: `form-group`, a box with a title, and `form-row`, which says what a control
//! in it is about. See `CONTROLS.md`.

use std::collections::HashMap;
use std::io;

use byo::protocol::Prop;

use crate::bars::{Em, Out};
use crate::forms::{class, frame, text};
use crate::state::expansion_prefix;

const GROUP: &str = "form-group";
const ROW: &str = "form-row";

/// The part of a row that changes a switch or a checkbox in it
const WHAT: &str = "what";

struct Piece {
    is_group: bool,
    prefix: String,
    props: HashMap<String, String>,
}

/// A part whose look depends on the theme, and its classes
type Look = (&'static str, String);

#[derive(Default)]
pub struct Rows {
    pieces: HashMap<String, Piece>,
    /// By the start of the IDs of their parts
    prefixes: HashMap<String, String>,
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
    fn get(&self, name: &str) -> &str {
        self.props.get(name).map_or("", String::as_str)
    }

    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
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
                "absolute order-1 left-2 top-0 h-5 px-1 flex flex-row items-center bg-surface",
            ),
            false => shown(has_title || has_note, "w-full flex flex-col gap-0.5"),
        };
        // So the line is in the middle of the title.
        let down = match is_etched && has_title {
            true => "mt-[9px]",
            false => "",
        };
        // Each row has a line above it. That of the first one that is seen is cut off here.
        let up = if is_etched { "" } else { "-mt-px" };
        let column = "w-full shrink-0 flex flex-col";
        vec![
            ("root", root),
            ("head", head),
            ("about", shown(has_note && !is_etched, "w-full flex")),
            ("box", format!("{column} {down} skin-form-group")),
            ("inside", shown(has_note && is_etched, "w-full flex pb-1")),
            ("clip", format!("{column} overflow-y-clip")),
            ("rows", format!("{column} {up}")),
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
                    em.upsert_with("view", &self.part("rows"), &look("rows"), |em| {
                        em.slot_push("_")?;
                        em.pop()
                    })
                })
            })
        })
    }

    // -- Rows --------------------------------------------------------------------------------

    fn line(&self, is_etched: bool) -> String {
        match is_etched {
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
        let column = "relative w-full flex flex-col";
        if self.get("label").is_empty() {
            let row = format!("{column} justify-center skin-form-row");
            return (row, String::new());
        }
        let what = "w-full flex flex-row items-center gap-3";
        match self.beside() {
            Beside::Never => (format!("{column} skin-form-row gap-2"), what.to_owned()),
            Beside::From(width) => (
                format!(
                    "{column} @{width}:flex-row @{width}:items-center skin-form-row \
                     @max-{width}:gap-2"
                ),
                format!("{what} @{width}:w-auto @{width}:flex-1 @{width}:min-w-0"),
            ),
        }
    }

    fn draw_label(&self, em: &mut Em, look: String) -> io::Result<()> {
        let is_disabled = self.is("disabled");
        let mut what = vec![class(look)];
        if !is_disabled {
            what.push(Prop::val("events", "click"));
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

    fn draw_row(&self, em: &mut Em, is_etched: bool) -> io::Result<()> {
        let look = format!(
            "relative w-full shrink-0 flex flex-col {} {}",
            self.get("class"),
            self.hidden()
        );
        let label = self.get("label");
        let mut root = vec![class(look)];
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
            })
        })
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
        let piece = Piece {
            is_group: props.get("kind").is_some_and(|k| k == GROUP),
            prefix: expansion_prefix(id),
            props,
        };
        let is_etched = self.is_etched;
        frame(out, |em| {
            em.expanded_with(seq, |em| match piece.is_group {
                true => piece.draw_group(em, is_etched),
                false => piece.draw_row(em, is_etched),
            })
        })?;
        self.prefixes.insert(piece.prefix.clone(), id.to_owned());
        self.pieces.insert(id.to_owned(), piece);
        Ok(())
    }

    /// What the theme says about groups
    pub fn set_etched(&mut self, out: Out, is_etched: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.is_etched, is_etched) == is_etched {
            return Ok(());
        }
        let mut pieces = self.pieces.values();
        frame(out, |em| pieces.try_for_each(|p| p.patch(em, is_etched)))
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
        true
    }
}
