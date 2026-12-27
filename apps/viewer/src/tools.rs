//! The bar with what one can draw with. The views of all pages share it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

/// As the pickers daemon calls them, with icons and labels, in groups
static TOOLS: [&[(&str, &str, &str)]; 4] = [
    &[
        ("select", "sf:cursorarrow fd:edit-select", "Select"),
        ("pen", "sf:pencil.tip fd:draw-freehand", "Pen"),
        ("marker", "sf:highlighter fd:draw-highlight", "Highlighter"),
        ("eraser", "sf:eraser fd:draw-eraser", "Eraser"),
    ],
    &[
        ("line", "sf:line.diagonal fd:draw-line", "Line"),
        ("arrow", "sf:arrow.up.right fd:draw-arrow", "Arrow"),
        ("rect", "sf:rectangle fd:draw-rectangle", "Rectangle"),
        ("oval", "sf:circle fd:draw-ellipse", "Oval"),
    ],
    &[
        ("text", "sf:textformat fd:draw-text", "Text"),
        ("note", "sf:note.text fd:note", "Note"),
        ("number", "sf:1.circle fd:draw-number", "Number"),
        ("signature", "sf:signature fd:document-sign", "Signature"),
    ],
    &[
        ("blur", "sf:drop.halffull fd:blurfx", "Blur"),
        ("pixels", "sf:mosaic fd:pixelart-trace", "Pixelate"),
        (
            "cover",
            "sf:rectangle.fill fd:draw-rectangle-filled",
            "Black Out",
        ),
    ],
];

const WIDTHS: &str = "1=Hairline\n2=Thin\n4=Medium\n8=Thick\n16=Very thick";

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
                let abouts = [("Drawing", 4), ("Shapes", 1), ("Text", 2), ("Redaction", 0)];
                for (i, (tools, (label, priority))) in TOOLS.iter().zip(abouts).enumerate() {
                    let props = about(label, priority);
                    page.put_with("button-group", &format!("group{n}-{i}"), &props, |page| {
                        for (name, icon, label) in *tools {
                            let flags =
                                [("selected", pen.tool == *name), ("disabled", is_disabled)];
                            button(page, &format!("tool{n}-{name}"), icon, label, &flags);
                        }
                    });
                }
                let item = [val("label", "Color"), val("priority", "5")];
                page.put_with("toolbar-item", &format!("item{n}-color"), &item, |page| {
                    let mut props = vec![
                        val("value", pen.color()),
                        val("variant", "bubble"),
                        flag("solid"),
                        flag("alpha"),
                        val("label", "Color"),
                    ];
                    flag_if(&mut props, "disabled", is_disabled);
                    page.put("color-well", &format!("color{n}"), &props);
                });
                let item = [val("label", "Line Width"), val("priority", "5")];
                page.put_with("toolbar-item", &format!("item{n}-width"), &item, |page| {
                    let mut props = vec![
                        val("options", WIDTHS),
                        val("variant", "bubble"),
                        flag("solid"),
                        val("value", &*pen.width),
                        val("label", "Line Width"),
                    ];
                    flag_if(&mut props, "disabled", is_disabled);
                    page.put("select", &format!("width{n}"), &props);
                });
                let props = about("Filled Shapes", 1);
                page.put_with("button-group", &format!("group{n}-fill"), &props, |page| {
                    let icon = "sf:square.fill fd:fill-color";
                    let flags = [("selected", pen.is_filled), ("disabled", is_disabled)];
                    button(page, &format!("do{n}-fill"), icon, "Filled Shapes", &flags);
                });
                let mut props = about("Undo", 3);
                props.push(flag("separators"));
                page.put_with("button-group", &format!("group{n}-past"), &props, |page| {
                    let undo = "sf:arrow.uturn.backward fd:edit-undo";
                    let redo = "sf:arrow.uturn.forward fd:edit-redo";
                    let bin = "sf:trash fd:edit-delete";
                    for (name, icon, label, can) in [
                        ("undo", undo, "Undo", can.undo),
                        ("redo", redo, "Redo", can.redo),
                        ("delete", bin, "Delete Annotation", can.delete),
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
