//! The bar with what one can draw with. The views of all pages share it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

/// As the pickers daemon calls them, with icons and labels, in groups
static TOOLS: [&[(&str, &str, &str)]; 4] = [
    &[
        (
            "select",
            "sf:cursorarrow fd:edit-select",
            tr_later!("Select"),
        ),
        ("pen", "sf:pencil.tip fd:draw-freehand", tr_later!("Pen")),
        (
            "marker",
            "sf:highlighter fd:draw-highlight",
            tr_later!("Highlighter"),
        ),
        ("eraser", "sf:eraser fd:draw-eraser", tr_later!("Eraser")),
    ],
    &[
        ("line", "sf:line.diagonal fd:draw-line", tr_later!("Line")),
        (
            "arrow",
            "sf:arrow.up.right fd:draw-arrow",
            tr_later!("Arrow"),
        ),
        (
            "rect",
            "sf:rectangle fd:draw-rectangle",
            tr_later!("Rectangle"),
        ),
        ("oval", "sf:circle fd:draw-ellipse", tr_later!("Oval")),
    ],
    &[
        ("text", "sf:textformat fd:draw-text", tr_later!("Text")),
        (
            "note",
            "sf:note.text fd:note",
            tr_later!("annotation", "Note"),
        ),
        (
            "number",
            "sf:1.circle fd:draw-number",
            trc_later!("mark", "Number"),
        ),
        (
            "signature",
            "sf:signature fd:document-sign",
            tr_later!("Signature"),
        ),
    ],
    &[
        // Translators: A tool that makes a part of a page unreadable
        ("blur", "sf:drop.halffull fd:blurfx", tr_later!("Blur")),
        (
            "pixels",
            "sf:mosaic fd:pixelart-trace",
            // Translators: A tool that hides a part of a picture under large squares
            tr_later!("Pixelate"),
        ),
        (
            "cover",
            "sf:rectangle.fill fd:draw-rectangle-filled",
            // Translators: The verb: a tool that covers a part of a page with black
            tr_later!("Black Out"),
        ),
    ],
];

/// Lines, as the options of a `select`
fn widths() -> String {
    let all = [
        (1, tr!("Hairline")),
        (2, tr!("Thin")),
        // Translators: How wide a line is
        (4, trc!("line", "Medium")),
        (8, tr!("Thick")),
        (16, tr!("Very thick")),
    ];
    all.map(|(width, label)| format!("{width}={label}"))
        .join("\n")
}

/// What new marks look like
#[derive(Debug, Clone, PartialEq)]
pub struct Pen {
    pub tool: String,
    color: String,
    /// Highlighters have a color of their own.
    marker: String,
    pub width: String,
    pub is_filled: bool,
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            tool: "pen".into(),
            color: "#e6332b".into(),
            marker: "#ffd600".into(),
            width: "4".into(),
            is_filled: false,
        }
    }
}

impl Pen {
    pub fn color(&self) -> &str {
        match &*self.tool {
            "marker" => &self.marker,
            _ => &self.color,
        }
    }

    pub fn set_color(&mut self, color: &str) {
        let own = match &*self.tool {
            "marker" => &mut self.marker,
            _ => &mut self.color,
        };
        color.clone_into(own);
    }
}

/// What can be done now
pub struct Can {
    /// Not while it is being saved
    pub draw: bool,
    pub undo: bool,
    pub redo: bool,
    /// A mark is selected.
    pub delete: bool,
}

/// What there is no space for goes into a menu, those with the lowest priority first.
fn about(label: &str, priority: i32) -> Vec<Prop> {
    vec![
        val("size", "sm"),
        val("label", label),
        val("priority", priority.to_string()),
    ]
}

fn button(page: &mut Page, id: &str, icon: &str, label: &str, flags: &[(&str, bool)]) {
    let mut props = vec![val("icon", icon), val("label", label)];
    for (name, is_set) in flags {
        flag_if(&mut props, name, *is_set);
    }
    page.put("button", id, &props);
}

pub fn draw(n: u64, pen: &Pen, can: &Can) -> Part {
    let is_disabled = !can.draw;
    Part::new("toolbar", format!("pens{n}"), |id, page| {
        let class = "w-full h-12 px-2 shrink-0";
        page.put_with(
            "toolbar",
            id,
            &[val("class", class), flag("solid")],
            |page| {
                let space = [flag("flexible")];
                page.put("toolbar-space", &format!("before{n}"), &space);
                let abouts = [
                    // Translators: The activity, not a picture: a group of tools
                    (tr!("Drawing"), 4),
                    (tr!("Shapes"), 1),
                    (tr!("Text"), 2),
                    // Translators: Tools that hide parts of a picture or document, such as with a black bar
                    (tr!("Redaction"), 0),
                ];
                for (i, (tools, (label, priority))) in TOOLS.iter().zip(abouts).enumerate() {
                    let props = about(label, priority);
                    page.put_with("button-group", &format!("group{n}-{i}"), &props, |page| {
                        for (name, icon, label) in *tools {
                            let flags =
                                [("selected", pen.tool == *name), ("disabled", is_disabled)];
                            button(
                                page,
                                &format!("tool{n}-{name}"),
                                icon,
                                tr_now!(label),
                                &flags,
                            );
                        }
                    });
                }
                let item = [val("label", tr!("Color")), val("priority", "5")];
                page.put_with("toolbar-item", &format!("item{n}-color"), &item, |page| {
                    let mut props = vec![
                        val("value", pen.color()),
                        val("variant", "bubble"),
                        flag("solid"),
                        flag("alpha"),
                        val("label", tr!("Color")),
                    ];
                    flag_if(&mut props, "disabled", is_disabled);
                    page.put("color-well", &format!("color{n}"), &props);
                });
                let item = [val("label", tr!("Line Width")), val("priority", "5")];
                page.put_with("toolbar-item", &format!("item{n}-width"), &item, |page| {
                    let mut props = vec![
                        val("options", widths()),
                        val("variant", "bubble"),
                        flag("solid"),
                        val("value", &*pen.width),
                        val("label", tr!("Line Width")),
                    ];
                    flag_if(&mut props, "disabled", is_disabled);
                    page.put("select", &format!("width{n}"), &props);
                });
                let props = about(tr!("Filled Shapes"), 1);
                page.put_with("button-group", &format!("group{n}-fill"), &props, |page| {
                    let icon = "sf:square.fill fd:fill-color";
                    let flags = [("selected", pen.is_filled), ("disabled", is_disabled)];
                    button(
                        page,
                        &format!("do{n}-fill"),
                        icon,
                        tr!("Filled Shapes"),
                        &flags,
                    );
                });
                let mut props = about(tr!("Undo"), 3);
                props.push(flag("separators"));
                page.put_with("button-group", &format!("group{n}-past"), &props, |page| {
                    let undo = "sf:arrow.uturn.backward fd:edit-undo";
                    let redo = "sf:arrow.uturn.forward fd:edit-redo";
                    let bin = "sf:trash fd:edit-delete";
                    for (name, icon, label, can) in [
                        ("undo", undo, tr!("Undo"), can.undo),
                        ("redo", redo, tr!("Redo"), can.redo),
                        ("delete", bin, tr!("Delete Annotation"), can.delete),
                    ] {
                        button(
                            page,
                            &format!("do{n}-{name}"),
                            icon,
                            label,
                            &[("disabled", !can)],
                        );
                    }
                });
                page.put("toolbar-space", &format!("after{n}"), &space);
            },
        );
    })
}
