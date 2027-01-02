//! What can be in front of a map: the compass, the scale, and who has made it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::tr;

use crate::geo;
use crate::ids::Ids;

/// How large the compass and the button below it are, and how far from each other and the edges
pub const COMPASS: f64 = 32.0;
pub const SPACE: f64 = 8.0;

/// How long the line for the scale is at most
const SCALE: f64 = 100.0;

/// Where something at the side is: in which row from the top, which is so far down. It can also be in a column, where it
/// needs nothing of this.
pub fn beside(size: (f64, f64), top: f64, row: f64) -> [Prop; 2] {
    [
        val("left", format!("{:.0}", size.0 - COMPASS - SPACE)),
        val(
            "top",
            format!("{:.0}", top + SPACE + row * (COMPASS + SPACE)),
        ),
    ]
}

fn position(place: &[Prop]) -> &'static str {
    match place.is_empty() {
        true => "shrink-0",
        false => "absolute",
    }
}

/// Where the north is, which also turns the map. It is `place`d by whoever shows it, and its name is `do-compass`.
pub fn compass(ids: &Ids, bearing: f64, place: &[Prop]) -> Part {
    let mut props = vec![
        val(
            "class",
            format!(
                "{} flex-row items-center justify-center skin-bubble skin-bubble-solid",
                position(place)
            ),
        ),
        val("width", COMPASS.to_string()),
        val("height", COMPASS.to_string()),
        val("events", "pointerdown,pointermove,pointerup,pointercancel"),
        val("cursor", "pointer"),
        val("aria-label", tr!("Compass")),
    ];
    props.extend_from_slice(place);
    // Not the negative number, as that would make -0 of 0.
    let turn = val("rotate", format!("{:.1}", 0.0 - bearing));
    let (needle, icon) = (ids.of("compass-needle"), ids.of("compass-icon"));
    Part::new("view", ids.of("do-compass"), |id, page| {
        page.put_with("view", id, &props, |page| {
            let class = "flex-row items-center justify-center pointer-events-none";
            page.put_with("view", &needle, &[val("class", class), turn], |page| {
                let props = [
                    val("name", "sf:location.north.fill fd:compass"),
                    val("size", "20"),
                    flag("accent"),
                ];
                page.put("icon", &icon, &props);
            });
        });
    })
}

/// A button next to the compass that tilts the map: `do-tilt`
pub fn tilt(ids: &Ids, pitch: f64, place: &[Prop]) -> Part {
    // It says what one gets, as the map shows what there is.
    let label = if pitch > 0.0 { "2D" } else { "3D" };
    button(ids, "tilt", vec![val("label", label)], place)
}

/// One of the round buttons at the side: `do-<name>`, in the view `<name>-place`. `what` is its label or icon.
pub fn button(ids: &Ids, name: &str, what: Vec<Prop>, place: &[Prop]) -> Part {
    let id = ids.of(&format!("do-{name}"));
    Part::new("view", ids.of(&format!("{name}-place")), |around, page| {
        let mut around_it = vec![val("class", position(place))];
        around_it.extend_from_slice(place);
        page.put_with("view", around, &around_it, |page| {
            let mut props = what;
            props.extend([
                val("variant", "bubble"),
                // Those of a phone are larger.
                val("class", "min-w-8 px-0"),
                flag("solid"),
            ]);
            page.put("button", &id, &props);
        });
    })
}

/// How long something on the map is
pub fn scale(ids: &Ids, meters: f64, is_imperial: bool) -> Part {
    let (label, width) = geo::scale_bar(meters, SCALE, is_imperial);
    let (text, line) = (ids.of("scale-text"), ids.of("scale-line"));
    Part::new("view", ids.of("scale"), |id, page| {
        let class = "shrink-0 px-1.5 py-1 flex-col gap-0.5 rounded-md bg-raised/80";
        page.view(id, class, |page| {
            page.text(&text, &label, "text-xs text-fg");
            let props = [
                val("class", "h-1 rounded-full bg-fg-muted"),
                val("width", format!("{width:.0}")),
            ];
            page.put("view", &line, &props);
        });
    })
}

/// Who has made the map, which always has to be there. It opens [`crate::sources::COPYRIGHT`].
pub fn credit(ids: &Ids, credit: &str, is_narrow: bool) -> Part {
    // All of it has to be there, so it has several lines if there is little space.
    let class = match is_narrow {
        true => "min-w-0 px-1.5 py-0.5 flex-row rounded-md bg-raised/80",
        false => "shrink-0 px-1.5 py-0.5 flex-row rounded-md bg-raised/80",
    };
    let text = ids.of("credit-text");
    Part::new(
        "view",
        ids.of("link-credit"),
        |id: &str, page: &mut Page| {
            page.press(id, class, |page| {
                page.text(&text, credit, "text-xs text-fg");
            });
        },
    )
}
