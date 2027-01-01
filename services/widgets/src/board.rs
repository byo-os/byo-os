//! A board with widgets, which people can add, move and remove.

use byo_kit::out::{flag, val};
use byo_kit::tr;
use byo_kit::widgets::Size;

use crate::manifest::Manifests;
use crate::store::Placed;
use crate::ui::Element;

pub const COLUMNS: usize = 4;
/// Between widgets, in pixels
pub const GAP: f64 = 12.0;
/// How wide a board is until the compositor has said it
pub const WIDTH: f64 = 296.0;

/// Where something is, in pixels
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn middle(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// How large a widget is on a board of this width
pub fn size(size: Size, width: f64) -> (f64, f64) {
    let cell = ((width - GAP * (COLUMNS - 1) as f64) / COLUMNS as f64).max(8.0);
    let (columns, rows) = size.cells();
    let side = |count: usize| count as f64 * (cell + GAP) - GAP;
    (side(columns).round(), side(rows).round())
}

/// Each widget is at the first place where it fits. Smaller ones after it can fill the gaps.
pub fn places(sizes: &[Size], width: f64) -> Vec<Rect> {
    let mut taken: Vec<[bool; COLUMNS]> = Vec::new();
    let cell = ((width - GAP * (COLUMNS - 1) as f64) / COLUMNS as f64).max(8.0);
    let all = sizes.iter().map(|one| {
        let (columns, rows) = one.cells();
        let fits = |taken: &[[bool; COLUMNS]], row: usize, column: usize| {
            let rows = taken.iter().skip(row).take(rows);
            rows.into_iter()
                .all(|r| !r[column..column + columns].iter().any(|t| *t))
        };
        let spots = (0..).flat_map(|row| (0..=COLUMNS - columns).map(move |column| (row, column)));
        // Small ones are only in the halves, so that they don't leave gaps that nothing fits into.
        let mut spots = spots.filter(|(_, column)| column % columns == 0);
        let (row, column) = spots
            .find(|(row, column)| fits(&taken, *row, *column))
            .expect("there is space further down");
        taken.resize(taken.len().max(row + rows), [false; COLUMNS]);
        for line in &mut taken[row..row + rows] {
            line[column..column + columns].fill(true);
        }
        let (w, h) = size(*one, width);
        Rect {
            x: (column as f64 * (cell + GAP)).round(),
            y: (row as f64 * (cell + GAP)).round(),
            width: w,
            height: h,
        }
    });
    all.collect()
}

/// Which place the middle of something is the closest to
pub fn nearest(places: &[Rect], dragged: Rect) -> usize {
    let (x, y) = dragged.middle();
    let far = |r: &Rect| {
        let (a, b) = r.middle();
        (a - x).powi(2) + (b - y).powi(2)
    };
    let nearest = (0..places.len()).min_by(|a, b| far(&places[*a]).total_cmp(&far(&places[*b])));
    nearest.unwrap_or(0)
}

/// What someone does with a board now
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Editing {
    /// The list of what can be added is open.
    pub has_gallery: bool,
    pub dragged: Option<Dragged>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dragged {
    pub id: String,
    /// Where it was when it was pressed, and the pointer then
    pub from: Rect,
    pub pressed: (f64, f64),
    /// How far it has moved since
    pub by: (f64, f64),
}

impl Dragged {
    pub fn now(&self) -> Rect {
        Rect {
            x: self.from.x + self.by.0,
            y: self.from.y + self.by.1,
            ..self.from
        }
    }
}

pub fn view(id: String, class: impl Into<String>, children: Vec<Element>) -> Element {
    Element {
        kind: "view",
        id,
        props: vec![val("class", class.into())],
        children,
    }
}

pub fn text(id: String, content: &str, class: &str) -> Element {
    Element {
        kind: "text",
        id,
        props: vec![val("content", content), val("class", class)],
        children: Vec::new(),
    }
}

pub fn icon(id: String, name: &str, size: u32, class: &str) -> Element {
    Element {
        kind: "icon",
        id,
        props: vec![
            val("name", name),
            val("size", size.to_string()),
            val("class", class),
        ],
        children: Vec::new(),
    }
}

fn button(id: String, label: &str, variant: &str) -> Element {
    Element {
        kind: "button",
        id,
        props: vec![
            val("label", label),
            val("variant", variant),
            val("size", "sm"),
        ],
        children: Vec::new(),
    }
}

/// A round button on the edge of a widget
fn corner(id: String, label: &str, icon_name: &str, place: &str) -> Element {
    let class = format!(
        "absolute {place} skin-widget-corner flex-row items-center justify-center cursor-pointer"
    );
    let inside = icon(format!("{id}-sign"), icon_name, 12, "text-fg");
    let mut corner = view(id, class, vec![inside]);
    corner
        .props
        .extend([val("events", "click"), val("tooltip", label)]);
    corner
}

/// A widget where it is, with `inside` as its frame
pub fn tile(
    board: &str,
    placed: &Placed,
    manifests: &Manifests,
    rect: Rect,
    editing: Option<&Editing>,
    inside: Element,
) -> Element {
    let id = format!("{board}-t-{}", placed.id);
    let dragged = editing.and_then(|e| e.dragged.as_ref());
    let is_dragged = dragged.is_some_and(|d| d.id == placed.id);
    let rect = match dragged {
        Some(dragged) if is_dragged => dragged.now(),
        _ => rect,
    };
    // What is dragged is always right below the pointer.
    let moves = if is_dragged {
        "opacity-90 scale-105"
    } else {
        "transition-all duration-300 ease-out"
    };
    let class = format!(
        "absolute left-[{}px] top-[{}px] w-[{}px] h-[{}px] {moves}",
        rect.x, rect.y, rect.width, rect.height
    );
    let mut children = vec![inside];
    if editing.is_some() {
        let part = |name: &str| format!("{board}-{name}-{}", placed.id);
        // Nothing in the widget can be pressed now.
        let mut cover = view(
            part("grip"),
            "absolute inset-0 skin-widget-shape cursor-grab",
            Vec::new(),
        );
        cover.props.extend([
            val(
                "events",
                "pointerdown, pointermove, pointerup, pointercancel",
            ),
            val("touch-action", "none"),
        ]);
        children.push(cover);
        children.push(corner(
            part("remove"),
            tr!("Remove"),
            "sf:minus fd:list-remove",
            "-left-0.5 -top-0.5",
        ));
        let known = manifests.widget(&placed.kind).map(|(_, w)| w);
        if known.is_some_and(|w| w.sizes().len() > 1) {
            let sign = "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen";
            children.push(corner(
                part("size"),
                tr!("Change Size"),
                sign,
                "-right-0.5 -bottom-0.5",
            ));
        }
        if known.is_some_and(|w| w.settings) {
            let sign = "sf:gearshape.fill fd:preferences-system";
            children.push(corner(
                part("settings"),
                tr!("Settings"),
                sign,
                "-right-0.5 -top-0.5",
            ));
        }
    }
    let mut tile = view(id, class, children);
    if editing.is_none() {
        tile.props.push(val("events", "pointerdown"));
    }
    tile
}

/// The buttons below the widgets, and the list of those that can be added
pub fn below(
    board: &str,
    manifests: &Manifests,
    editing: Option<&Editing>,
    is_empty: bool,
) -> Vec<Element> {
    let row = |children| {
        let class = "w-full flex-row items-center justify-center gap-2";
        view(format!("{board}-buttons"), class, children)
    };
    let Some(editing) = editing else {
        let label = if is_empty {
            tr!("Add Widgets")
        } else {
            tr!("Edit Widgets")
        };
        return vec![row(vec![button(format!("{board}-edit"), label, "ghost")])];
    };
    let done = button(format!("{board}-done"), tr!("Done"), "primary");
    if !editing.has_gallery {
        let add = button(format!("{board}-add"), tr!("Add Widget"), "default");
        return vec![row(vec![add, done])];
    }
    let mut rows = Vec::new();
    for manifest in manifests.all() {
        for widget in &manifest.widget {
            let kind = format!("{}.{}", manifest.name, widget.id);
            // IDs can't have a dot.
            let id = format!("{board}-new-{}-_-{}", manifest.name, widget.id);
            let part = |name: &str| format!("{id}-{name}");
            let words = vec![
                text(
                    part("name"),
                    crate::manifest::TEXTS.of(&widget.name),
                    "w-full text-sm font-medium text-fg truncate",
                ),
                text(
                    part("about"),
                    crate::manifest::TEXTS.of(&widget.about),
                    "w-full text-xs text-fg-muted",
                ),
            ];
            let children = vec![
                icon(part("icon"), &widget.icon, 24, "text-fg-muted"),
                view(part("words"), "flex-1 min-w-0 flex-col", words),
                icon(
                    part("plus"),
                    "sf:plus.circle.fill fd:list-add",
                    20,
                    "text-success",
                ),
            ];
            let class = "w-full shrink-0 flex-row items-center gap-3 px-2 py-1.5 rounded-control";
            let mut row = view(id, class, children);
            row.props.extend([
                val("events", "click"),
                val("cursor", "pointer"),
                val(
                    "tooltip",
                    tr!("Add {name}", name = crate::manifest::TEXTS.of(&widget.name)),
                ),
            ]);
            rows.push((
                crate::manifest::TEXTS.of(&widget.name).to_lowercase(),
                kind,
                row,
            ));
        }
    }
    rows.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let rows: Vec<Element> = rows.into_iter().map(|(.., row)| row).collect();
    let mut list = Element {
        kind: "scroll-view",
        id: format!("{board}-gallery"),
        props: vec![
            val("class", "w-full h-64 skin-tile-group"),
            val("events", "none"),
        ],
        children: vec![view(
            format!("{board}-gallery-in"),
            "w-full min-h-full self-start shrink-0 flex-col p-1.5",
            rows,
        )],
    };
    list.props.push(flag("fits"));
    vec![list, row(vec![done])]
}

/// The name of the widget that the ID of a row in the list is for
pub fn kind_of_row(rest: &str) -> Option<String> {
    let (manifest, widget) = rest.split_once("-_-")?;
    Some(format!("{manifest}.{widget}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(Size::Mini, WIDTH), (142.0, 65.0));
        assert_eq!(size(Size::Small, WIDTH), (142.0, 142.0));
        assert_eq!(size(Size::Medium, WIDTH), (296.0, 142.0));
        assert_eq!(size(Size::Large, WIDTH), (296.0, 296.0));
    }

    #[test]
    fn they_fill_the_gaps() {
        use Size::{Large, Medium, Mini, Small};
        let at = |sizes: &[Size]| -> Vec<(f64, f64)> {
            let places = places(sizes, WIDTH);
            places.iter().map(|r| (r.x, r.y)).collect()
        };
        assert_eq!(
            at(&[Small, Mini, Mini]),
            [(0.0, 0.0), (154.0, 0.0), (154.0, 77.0)]
        );
        assert_eq!(
            at(&[Small, Medium, Small]),
            [(0.0, 0.0), (0.0, 154.0), (154.0, 0.0)]
        );
        assert_eq!(at(&[Large, Mini]), [(0.0, 0.0), (0.0, 308.0)]);
        // Nothing is over something else.
        let all = places(&[Mini, Small, Medium, Mini, Large, Small, Mini], 400.0);
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                let apart = a.x >= b.x + b.width
                    || b.x >= a.x + a.width
                    || a.y >= b.y + b.height
                    || b.y >= a.y + a.height;
                assert!(apart, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn where_it_is_dropped() {
        let all = places(&[Size::Small, Size::Small, Size::Medium], WIDTH);
        assert_eq!(nearest(&all, all[2]), 2);
        let mut moved = all[0];
        moved.x += 90.0;
        assert_eq!(nearest(&all, moved), 1);
    }
}
