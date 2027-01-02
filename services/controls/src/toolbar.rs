//! Buttons that are bubbles, and groups of them that share one. See `BUTTONS.md`.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::localized::second;

use crate::aria;
use crate::bars::Place;
use crate::expand::{STACKED, is_stacked, patch_second, sign_of};
use crate::keys;
use crate::native;
use crate::signs::Sign;
use crate::state::{ControlKind, ControlState};

/// What a button in a group knows about that. An app can't use names like these.
const GROUP_SIZE: &str = "group:size";
/// The group is in a toolbar.
const GROUP_IN_BAR: &str = "group:in-bar";
const GROUP_LINES: &str = "group:separators";
/// `first`, `middle`, `last` or `only`
const GROUP_AT: &str = "group:at";

/// All that is in a group goes back or forward. The group knows that as well as its buttons.
const IS_NAVIGATION: &str = "group:navigation";
/// Nothing in a group can be pressed.
const IS_IDLE: &str = "group:idle";

/// Where something is in a toolbar
const ORDER: &str = "bar:order";
const HIDDEN: &str = "bar:hidden";
const IN_BAR: &str = "bar:in";
const HELD: &str = "bar:held";
const ON_PHONE: &str = "bar:phone";

/// It is on top of a picture or so, and has to stand out from anything.
pub const SOLID: &str = "solid";

/// It goes back to the page before, in a toolbar, but isn't one of the things in it.
pub const GOES_BACK: &str = "goes-back";

/// It is at one end of a toolbar, and isn't one of the things in it either.
pub const AT_END: &str = "at-end";

/// It stands for a field in a toolbar that there is no space for, and isn't one of the things in it either.
pub const UNFOLDS: &str = "unfolds";

/// A menu opens next to it, so it does what it does as soon as it is pressed. One can go on to an item then
/// without lifting the finger.
pub const OPENS_MENU: &str = "opens-menu";

/// It is only to look at.
const SAMPLE: &str = "bar:sample";

pub fn is_set(props: &HashMap<String, String>, name: &str) -> bool {
    props.get(name).is_some_and(|v| v != "false")
}

pub fn opens_menu(button: &ControlState) -> bool {
    is_set(&button.props, OPENS_MENU)
}

/// What a bubble is, if it is `solid`, too. Only what can be pressed is one. Otherwise there is
/// just its outline.
pub fn bubble_skins(name: &str, is_disabled: bool, is_solid: bool) -> String {
    let is = format!("skin-{name}");
    match (is_disabled, is_solid) {
        (true, true) => format!("{is} {is}-disabled {is}-solid-disabled"),
        (true, false) => format!("{is} {is}-disabled"),
        (false, true) => format!("{is} {is}-solid"),
        (false, false) => is,
    }
}

/// Tell a button about the group that it is in.
pub fn put_into(props: &mut HashMap<String, String>, group: &ControlState) {
    if group.props.contains_key(IN_BAR) {
        props.insert(GROUP_IN_BAR.to_owned(), String::new());
    }
    let size = group.props.get("size").cloned().unwrap_or_default();
    props.insert(GROUP_SIZE.to_owned(), size);
    if is_set(&group.props, "separators") {
        props.insert(GROUP_LINES.to_owned(), String::new());
    }
}

/// Where a button is in its group
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupSpot {
    at: &'static str,
    pub is_navigation: bool,
    pub is_idle: bool,
}

/// The spots of the buttons of a group, whose props these are
pub fn spots(buttons: &[&HashMap<String, String>]) -> Vec<GroupSpot> {
    let is_navigation = !buttons.is_empty() && buttons.iter().all(|b| way(b).is_some());
    let is_idle = !buttons.is_empty() && buttons.iter().all(|b| is_set(b, "disabled"));
    let last = buttons.len().saturating_sub(1);
    let spot = |i: usize| GroupSpot {
        at: match i {
            0 if last == 0 => "only",
            0 => "first",
            _ if i == last => "last",
            _ => "middle",
        },
        is_navigation,
        is_idle,
    };
    (0..buttons.len()).map(spot).collect()
}

/// Tell a button about its spot. Returns whether that is new, and whether it has to be drawn in another way.
pub fn put_spot(props: &mut HashMap<String, String>, spot: GroupSpot) -> (bool, bool) {
    let old = props.insert(GROUP_AT.to_owned(), spot.at.to_owned());
    let is_new = old.is_none_or(|old| old != spot.at);
    (is_new, put_navigation(props, spot.is_navigation))
}

/// Tell a group whether it is for going back and forward. Returns whether it looks different now, which it only does if
/// the theme has round buttons for that.
pub fn put_navigation(props: &mut HashMap<String, String>, is_it: bool) -> bool {
    let was_it = props.contains_key(IS_NAVIGATION);
    match is_it {
        true => props.insert(IS_NAVIGATION.to_owned(), String::new()),
        false => props.remove(IS_NAVIGATION),
    };
    was_it != is_it && IS_ROUND.get()
}

/// Tell a group whether nothing in it can be pressed. Returns whether that is new.
pub fn put_idle(props: &mut HashMap<String, String>, is_it: bool) -> bool {
    let was_it = props.contains_key(IS_IDLE);
    match is_it {
        true => props.insert(IS_IDLE.to_owned(), String::new()),
        false => props.remove(IS_IDLE),
    };
    was_it != is_it
}

thread_local! {
    /// Whether the theme has round buttons for going back and forward
    static IS_ROUND: Cell<bool> = const { Cell::new(false) };
}

/// Returns whether that is new.
pub fn set_round(is_round: bool) -> bool {
    IS_ROUND.replace(is_round) != is_round
}

/// Where a button goes, as its icon says. Apps don't have to know that themes care about it.
fn way(props: &HashMap<String, String>) -> Option<Sign> {
    let icon = props.get("icon")?;
    icon.split_whitespace().find_map(|name| match name {
        "fd:go-previous" | "sf:arrow.left" | "sf:chevron.left" => Some(Sign::Back),
        "fd:go-next" | "sf:arrow.right" | "sf:chevron.right" => Some(Sign::Forward),
        _ => None,
    })
}

/// The arrow of a button that can be round
fn round_sign(button: &ControlState) -> Option<Sign> {
    let props = &button.props;
    // Alone, it is in the toolbar of a narrow window, and goes back to the list.
    let can_be_it = match props.contains_key(GROUP_SIZE) {
        true => props.contains_key(IS_NAVIGATION),
        false => {
            let is_in_bar = props.contains_key(IN_BAR) || props.contains_key(GOES_BACK);
            is_in_bar && !props.contains_key("tone")
        }
    };
    way(props).filter(|_| can_be_it)
}

/// The same, if the theme has those
fn arrow(button: &ControlState) -> Option<Sign> {
    round_sign(button).filter(|_| IS_ROUND.get())
}

/// Whether it looks different depending on `set_round`
pub fn can_be_round(state: &ControlState) -> bool {
    match state.kind() {
        ControlKind::Button => is_ours(state) && round_sign(state).is_some(),
        ControlKind::ButtonGroup => state.props.contains_key(IS_NAVIGATION),
        _ => false,
    }
}

/// Tell something about its place in a toolbar.
pub fn put_at(props: &mut HashMap<String, String>, place: Place) {
    props.insert(IN_BAR.to_owned(), String::new());
    props.remove(ORDER);
    props.remove(HIDDEN);
    props.remove(HELD);
    props.remove(ON_PHONE);
    if place.is_on_phone {
        props.insert(ON_PHONE.to_owned(), String::new());
    }
    if place.is_held {
        props.insert(HELD.to_owned(), String::new());
    }
    if let Some(order) = place.order {
        props.insert(ORDER.to_owned(), order.to_string());
    }
    if place.is_hidden {
        props.insert(HIDDEN.to_owned(), String::new());
    }
}

/// Something in a toolbar has another place, or everything there looks different now, such as with its name below it.
pub fn patch_place<W: Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    place: Place,
    is_about_caption: bool,
) -> io::Result<()> {
    if state.is_native {
        return native::draw(em, state);
    }
    let mut props = place.props();
    props.push(Prop::val("class", place_class(hidden(state))));
    em.patch("view", &part(state, "root"), &props)?;
    if is_about_caption {
        em.patch_with("view", &part(state, "root"), &[], |em| {
            let caption = caption(state).filter(|_| is_labeled(state));
            patch_caption(em, &part(state, "caption"), caption, state.disabled)
        })?;
    }
    match state.kind() {
        ControlKind::ButtonGroup => patch_group(em, state),
        _ => patch_icon(em, state),
    }
}

thread_local! {
    /// Whether what is in toolbars has its name below it, as people or their theme want it
    static HAS_CAPTIONS: Cell<bool> = const { Cell::new(false) };
}

/// Returns whether that is new.
pub fn set_captions(has_captions: bool) -> bool {
    HAS_CAPTIONS.replace(has_captions) != has_captions
}

/// There is no space for that on a phone.
pub fn shows_captions(is_on_phone: bool) -> bool {
    HAS_CAPTIONS.get() && !is_on_phone
}

/// How high names are. The compositor and the window daemon make toolbars higher by the same.
const CAPTION: u32 = 14;

/// How high everything above the names is, so that these are in one line
pub fn row_height() -> u32 {
    let large = LARGE.get();
    let large = if large > 0 { large + AROUND } else { 0 };
    HEIGHT.get().max(large)
}

/// What is around something in a toolbar and its name
pub fn place_class(hidden: &str) -> String {
    format!("flex-col items-center shrink-0 {hidden}")
}

/// Draw the name below something, or take it away. This is inside what `place_class` is for.
pub fn patch_caption<W: Write>(
    em: &mut Emitter<W>,
    id: &str,
    caption: Option<&str>,
    is_disabled: bool,
) -> io::Result<()> {
    let Some(caption) = caption else {
        return em.destroy("text", id);
    };
    let faint = if is_disabled {
        "skin-toolbar-caption-disabled"
    } else {
        ""
    };
    let class = format!(
        "h-[{CAPTION}px] max-w-28 truncate text-center pointer-events-none skin-toolbar-caption {faint}"
    );
    let props = [
        // It says what it is, not that a window opens.
        Prop::val("content", caption.trim_end_matches('…').to_owned()),
        Prop::val("class", class),
    ];
    em.upsert("text", id, &props)
}

/// The name of a button or group. A button that says it already doesn't have it twice.
fn caption(state: &ControlState) -> Option<&str> {
    let label = state.props.get("label").map_or("", String::as_str);
    let has_picture = || state.props.contains_key("icon") || sign_of(state).is_some();
    (state.kind() == ControlKind::ButtonGroup || has_picture()).then_some(label)
}

fn is_labeled(state: &ControlState) -> bool {
    let props = &state.props;
    props.contains_key(IN_BAR)
        && shows_captions(props.contains_key(ON_PHONE))
        && caption(state).is_some()
}

/// The view that looks like a button or group. In a toolbar, it is in another one, together with its name.
pub fn look_part(state: &ControlState) -> String {
    let is_inside = state.props.contains_key(IN_BAR);
    part(state, if is_inside { "look" } else { "root" })
}

/// What is above and below something that is lower than others next to it
fn margins(state: &ControlState, height: u32) -> String {
    match is_labeled(state) {
        true => {
            let rest = row_height().saturating_sub(height);
            format!("mt-[{}px] mb-[{}px]", rest / 2, rest - rest / 2)
        }
        false => String::new(),
    }
}

/// Those of the root of something that may be in a toolbar
fn place_props(props: &HashMap<String, String>) -> Option<Prop> {
    let order = props.get(ORDER)?;
    Some(Prop::val("order", order.clone()))
}

/// Whether a button looks as they do here
pub fn is_ours(button: &ControlState) -> bool {
    let props = &button.props;
    props.contains_key(GROUP_SIZE)
        || props.contains_key(IN_BAR)
        || props.get("variant").is_some_and(|v| v == "bubble")
}

/// Draw a button or group, in a view for its place if it is in a toolbar. That has `place` and the rest of what is
/// about its place.
fn draw_placed<W: Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    mut place: Vec<Prop>,
    look: Vec<Prop>,
    draw: impl FnOnce(&mut Emitter<W>) -> io::Result<()>,
) -> io::Result<()> {
    if !state.props.contains_key(IN_BAR) {
        place.extend(look);
        return em.upsert_with("view", &part(state, "root"), &place, draw);
    }
    place.push(Prop::val("class", place_class(hidden(state))));
    place.extend(place_props(&state.props));
    em.upsert_with("view", &part(state, "root"), &place, |em| {
        em.upsert_with("view", &look_part(state), &look, draw)?;
        match is_labeled(state) {
            true => patch_caption(em, &part(state, "caption"), caption(state), state.disabled),
            false => Ok(()),
        }
    })
}

pub fn expand_group<W: Write>(em: &mut Emitter<W>, group: &ControlState) -> io::Result<()> {
    // Tab goes to one of the buttons, and arrows to the others.
    let mut place = vec![Prop::flag("focus-group")];
    if group.props.contains_key(IN_BAR) {
        place.push(Prop::val("events", "resize"));
    }
    let look = vec![Prop::val("class", group_class(group))];
    draw_placed(em, group, place, look, |em| {
        em.slot_push("_")?;
        em.pop()
    })
}

pub fn patch_group<W: Write>(em: &mut Emitter<W>, group: &ControlState) -> io::Result<()> {
    if group.is_native {
        return native::draw(em, group);
    }
    let class = [Prop::val("class", group_class(group))];
    em.patch("view", &look_part(group), &class)?;
    match is_labeled(group) {
        true => em.patch_with("view", &part(group, "root"), &[], |em| {
            patch_caption(em, &part(group, "caption"), caption(group), group.disabled)
        }),
        false => Ok(()),
    }
}

fn group_class(group: &ControlState) -> String {
    let class = group.props.get("class").map_or("", String::as_str);
    // The line of the first button is cut off, as it is to the left of it.
    let is_solid = is_set(&group.props, SOLID);
    let shown = margins(group, HEIGHT.get());
    if group.props.contains_key(IS_NAVIGATION) && IS_ROUND.get() {
        return format!("flex-row items-center shrink-0 skin-navigation {class} {shown}");
    }
    let skins = bubble_skins("group", group.disabled, is_solid);
    // Where nothing separates them, what is selected has to stand out from it.
    let has_lines = is_set(&group.props, "separators") && !group.disabled && !is_solid;
    let lines = if has_lines { "skin-group-lines" } else { "" };
    let is_idle = group.props.contains_key(IS_IDLE) && !group.disabled && !is_solid;
    let idle = if is_idle { "skin-group-idle" } else { "" };
    format!("flex-row h-tool shrink-0 overflow-clip {skins} {lines} {idle} {class} {shown}")
}

/// While something is dragged, there is only the space for it.
fn hidden(state: &ControlState) -> &'static str {
    let is = |name| state.props.contains_key(name);
    match (is(HIDDEN), is(HELD)) {
        (true, _) => "hidden",
        (_, true) => "opacity-0",
        _ => "",
    }
}

/// How buttons look in a toolbar, without being any. `group` has the props of one that they are in.
pub fn draw_sample<W: Write>(
    em: &mut Emitter<W>,
    id: &str,
    group: Option<&HashMap<String, String>>,
    buttons: &[HashMap<String, String>],
) -> io::Result<()> {
    let sample = |kind, id: &str, props: &HashMap<String, String>| {
        let mut props = props.clone();
        // It can be used, wherever it is now.
        for name in ["disabled", ORDER, HIDDEN, HELD] {
            props.remove(name);
        }
        props.insert("variant".to_owned(), "bubble".to_owned());
        props.insert(SAMPLE.to_owned(), String::new());
        ControlState::new(kind, id, &props)
    };
    let draw = |em: &mut Emitter<W>, group: Option<&ControlState>| {
        // They know their spots already, as they are those of the toolbar.
        for (n, props) in buttons.iter().enumerate() {
            let mut button = sample(ControlKind::Button, &format!("{id}-b{n}"), props);
            button.props.remove(IN_BAR);
            if let Some(group) = group {
                put_into(&mut button.props, group);
            }
            expand_button(em, &button)?;
        }
        Ok(())
    };
    let Some(group) = group else {
        return draw(em, None);
    };
    let mut group = sample(ControlKind::ButtonGroup, id, group);
    group.props.remove(IN_BAR);
    let props = [
        Prop::val("class", group_class(&group)),
        Prop::flag("focus-group"),
    ];
    em.upsert_with("view", &part(&group, "root"), &props, |em| {
        draw(em, Some(&group))
    })
}

thread_local! {
    /// How high buttons are in a toolbar, as the theme says
    static HEIGHT: Cell<u32> = const { Cell::new(USUAL_HEIGHT) };
}
const USUAL_HEIGHT: u32 = 32;

/// `None` is for what it is without a theme. Returns whether icons have another size now.
pub fn set_height(height: Option<f64>) -> bool {
    let height = height.map_or(USUAL_HEIGHT, |h| h.clamp(18.0, 44.0).round() as u32);
    HEIGHT.replace(height) != height
}

thread_local! {
    /// How large the icons of buttons are that are alone in a toolbar, or 0 if they are like the others
    static LARGE: Cell<u32> = const { Cell::new(0) };
}

/// What is around such an icon
const AROUND: u32 = 2;

/// Returns whether that is new.
pub fn set_large_icons(size: Option<f64>) -> bool {
    let size = size.map_or(0, |s| s.clamp(16.0, 40.0).round() as u32);
    LARGE.replace(size) != size
}

/// The size of the icon of a button, if the theme has larger ones for it
fn large_icon(button: &ControlState) -> Option<u32> {
    let props = &button.props;
    let can_be_it = props.contains_key(IN_BAR)
        && !props.contains_key(ON_PHONE)
        && !props.contains_key(GROUP_SIZE)
        && !props.contains_key("size")
        && props.contains_key("icon");
    Some(LARGE.get()).filter(|size| can_be_it && *size > 0)
}

/// Icons have to fit into lower buttons.
fn icon_size(button: &ControlState) -> u32 {
    if let Some(size) = large_icon(button) {
        return size;
    }
    let is_small = button.props.get(GROUP_SIZE).is_some_and(|s| s == "sm");
    let usual = if is_small { 20 } else { 24 };
    usual.min(HEIGHT.get() - 4)
}

/// What a platform that draws a button or group has to know about its place
pub struct Spot<'a> {
    pub is_in_bar: bool,
    pub is_in_group: bool,
    /// `first`, `middle`, `last` or `only` in the group
    pub at: Option<&'static str>,
    pub is_navigation: bool,
    /// It shows what there was no space for
    pub is_overflow: bool,
    pub is_solid: bool,
    pub has_caption: bool,
    pub order: Option<&'a str>,
    /// The class for something that isn't to be seen now
    pub hidden: &'static str,
}

pub fn spot(state: &ControlState) -> Spot<'_> {
    let props = &state.props;
    let has = |name: &str| props.contains_key(name);
    let at = props.get(GROUP_AT).map(String::as_str);
    let at = at.and_then(|at| {
        let all = ["first", "middle", "last", "only"];
        all.into_iter().find(|a| *a == at)
    });
    Spot {
        is_in_bar: [IN_BAR, GROUP_IN_BAR, GOES_BACK, AT_END, UNFOLDS]
            .into_iter()
            .any(has),
        is_in_group: has(GROUP_SIZE),
        at: at.filter(|_| has(GROUP_SIZE)),
        is_navigation: has(IS_NAVIGATION) || has(GOES_BACK),
        is_overflow: has(AT_END),
        is_solid: is_set(props, SOLID),
        has_caption: is_labeled(state),
        order: props.get(ORDER).map(String::as_str),
        hidden: hidden(state),
    }
}

pub fn root(state: &ControlState) -> String {
    part(state, "root")
}

fn part(state: &ControlState, name: &str) -> String {
    format!("{}-{name}", state.id_prefix)
}

/// The color of one that stands out, unless it can't be used
fn tone(button: &ControlState) -> Option<&str> {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    let tone = button.props.get("tone").map(String::as_str);
    tone.filter(|_| is_alone && !button.disabled)
}

pub fn root_class(button: &ControlState) -> String {
    let props = &button.props;
    let is_alone = !props.contains_key(GROUP_SIZE);
    if arrow(button).is_some() {
        // A bit larger than the others
        let size = HEIGHT.get() + 2;
        return format!(
            "relative w-[{size}px] h-[{size}px] shrink-0 flex-row items-center justify-center {}",
            shown(button, size)
        );
    }
    let has_picture = props.contains_key("icon") || sign_of(button).is_some();
    let width = match (has_picture, is_alone) {
        (true, true) => "w-tool",
        (true, false) if props[GROUP_SIZE] == "sm" => "w-9",
        (true, false) => "w-tool-wide",
        // One with a single digit is as wide as it is high.
        _ => "px-3 min-w-tool",
    };
    let is_solid = is_set(props, SOLID);
    let mut skins = match tone(button) {
        _ if !is_alone => "skin-group-item".to_owned(),
        Some("accent") => "skin-bubble skin-bubble-accent".to_owned(),
        Some("danger") => "skin-bubble skin-bubble-danger".to_owned(),
        // Deeper than the others
        Some("quiet") if !is_solid => "skin-bubble skin-bubble-quiet".to_owned(),
        _ => bubble_skins("bubble", button.disabled, is_solid),
    };
    let is_plain = matches!(tone(button), None | Some("quiet"));
    if is_alone && is_plain && !button.disabled && is_set(props, "raised") {
        skins.push_str(" skin-bubble-raised");
    }
    let (height, width) = match (props.get("size").map(String::as_str), is_alone) {
        (Some("sm"), true) => ("h-7", if width == "w-tool" { "w-7" } else { "px-2.5" }),
        (Some("lg"), true) => ("h-10", if width == "w-tool" { "w-10" } else { "px-4" }),
        (Some("xl"), true) => ("h-12", if width == "w-tool" { "w-12" } else { "px-5" }),
        // Within the border that the group may have, so that nothing of it is cut off
        (_, false) => ("h-full", width),
        _ => ("h-tool", width),
    };
    let large = large_icon(button).map(|icon| icon + AROUND);
    let own = large.map(|size| format!("w-[{size}px] h-[{size}px]"));
    let size = own.unwrap_or_else(|| format!("{height} {width}"));
    // What the app says about its place and size counts more. Toolbars decide that themselves.
    let class = match is_alone && !props.contains_key(IN_BAR) {
        true => props.get("class").map_or("", String::as_str),
        false => "",
    };
    let stacked = if is_stacked(button) { STACKED } else { "" };
    format!(
        "relative flex-row {size} shrink-0 items-center justify-center {skins}{stacked} {class} {}",
        shown(button, large.unwrap_or_else(|| HEIGHT.get()))
    )
}

/// What is around it says whether it is there, if it is in a toolbar.
fn shown(button: &ControlState, height: u32) -> String {
    match button.props.contains_key(IN_BAR) {
        true => margins(button, height),
        false => hidden(button).to_owned(),
    }
}

/// What is behind the icon
fn back_class(button: &ControlState) -> String {
    let is_alone = !button.props.contains_key(GROUP_SIZE);
    // The group cuts off what is outside of it, so this is around what is inside.
    let ring = if button.shows_focus() {
        "skin-button-focus"
    } else {
        ""
    };
    if arrow(button).is_some() {
        let is_pressed = button.pressed() || is_set(&button.props, "pressed");
        let state = match (is_pressed, button.hover()) {
            _ if button.disabled => "skin-navigation-button-disabled",
            (true, _) => "skin-navigation-button-pressed",
            (_, true) => "skin-navigation-button-hover",
            _ => "",
        };
        return format!(
            "absolute inset-0 pointer-events-none skin-navigation-button {state} {ring}"
        );
    }
    // On top of the others, for themes where each button of a group has a shape of its own
    let (own, own_selected) = match (is_alone, is_set(&button.props, "selected")) {
        (true, _) => ("", ""),
        (false, false) => ("skin-group-back", ""),
        (false, true) => ("skin-group-back", "skin-group-selected"),
    };
    let at = match button.props.get(GROUP_AT).map(String::as_str) {
        Some("first") if !is_alone => "skin-group-first",
        Some("last") if !is_alone => "skin-group-last",
        Some("only") if !is_alone => "skin-group-only",
        _ => "",
    };
    let place = if is_alone {
        "inset-0"
    } else {
        "inset-tool-back"
    };
    let is_pressed = button.pressed() || is_set(&button.props, "pressed");
    let state = match (is_pressed, button.hover()) {
        _ if button.disabled => "",
        _ if is_set(&button.props, "selected") => "skin-bubble-selected",
        (true, _) if tone(button).is_some() => "skin-bubble-toned-pressed",
        (_, true) if tone(button).is_some() => "skin-bubble-toned-hover",
        (true, _) => "skin-bubble-pressed",
        (_, true) => "skin-bubble-hover",
        _ => "",
    };
    format!(
        "absolute {place} pointer-events-none skin-bubble-back {own} {at} {state} {own_selected} \
         {ring}"
    )
}

pub fn expand_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let props = &button.props;
    let class = |class: String| Prop::val("class", class);
    let mut root = Vec::new();
    let resizes = if props.contains_key(IN_BAR) {
        ",resize"
    } else {
        ""
    };
    if button.disabled {
        let blur = if button.has_focus { "focus,blur" } else { "" };
        let events = format!("{blur}{resizes}");
        let events = events.trim_start_matches(',');
        if !events.is_empty() {
            root.push(Prop::val("events", events.to_owned()));
        }
    }
    if !button.disabled && !props.contains_key(SAMPLE) {
        root.extend([
            Prop::val("events", format!("{}{resizes}", keys::EVENTS)),
            Prop::val("pointer-events", "auto"),
        ]);
        root.extend(keys::focusable(false));
        // Holding it is nothing else, and nothing below it scrolls.
        root.extend(opens_menu(button).then(|| Prop::val("touch-action", "none")));
    }
    let sign = sign_of(button);
    // What it says is its name, unless there is only a picture.
    let is_picture = sign.is_some() || props.contains_key("icon");
    let label = props.get("label").filter(|_| is_picture);
    let name = props.get("aria-label").or(label);
    if let Some(name) = name.or(props.get("tooltip").filter(|_| is_picture)) {
        root.push(Prop::val("aria-label", name.clone()));
    }
    root.push(aria::role("button"));
    root.extend(opens_menu(button).then(|| Prop::val("aria-haspopup", "menu")));
    root.extend(aria::disabled(button.disabled));
    draw_placed(em, button, root, vec![class(root_class(button))], |em| {
        draw_inside(em, button)
    })?;
    if second::is_on() {
        patch_second(em, button)
    } else {
        Ok(())
    }
}

/// Whether there can be a second label in it. In toolbars and groups, there is no space for that.
pub fn has_space(button: &ControlState) -> bool {
    !button.props.contains_key(IN_BAR) && !button.props.contains_key(GROUP_SIZE)
}

/// What its label looks like
pub fn label_skins(button: &ControlState) -> String {
    let color = match tone(button) {
        Some("accent") => "skin-bubble-accent-label",
        Some("danger") => "skin-bubble-danger-label",
        _ if button.disabled => "skin-bubble-label-disabled",
        _ => "",
    };
    format!("skin-bubble-label {color}")
}

fn draw_inside<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    let props = &button.props;
    let class = |class: String| Prop::val("class", class);
    let arrow = arrow(button);
    if props.contains_key(GROUP_LINES) && arrow.is_none() {
        let line = "absolute start-[-1px] top-1/4 w-px h-1/2 pointer-events-none skin-group-line";
        em.upsert("view", &part(button, "line"), &[class(line.to_owned())])?;
    }
    em.upsert("view", &part(button, "back"), &[class(back_class(button))])?;
    if let Some(arrow) = arrow {
        let look =
            "relative flex pointer-events-none rtl:-scale-x-100 skin-navigation-arrow".to_owned();
        let color = match button.disabled {
            true => "skin-navigation-sign skin-navigation-sign-disabled",
            false => "skin-navigation-sign",
        };
        return em.upsert_with("view", &part(button, "arrow"), &[class(look)], |em| {
            arrow.draw_in(em, true, color, |name| {
                part(button, &format!("arrow-{name}"))
            })
        });
    }
    let faint = if button.disabled { "opacity-35" } else { "" };
    if let Some(sign) = sign_of(button) {
        let look = format!("relative flex pointer-events-none {faint}");
        return em.upsert_with("view", &part(button, "signs"), &[class(look)], |em| {
            sign.draw_in(em, true, "skin-button-sign", |name| {
                part(button, &format!("sign-{name}"))
            })
        });
    }
    if let Some(icon) = props.get("icon") {
        let icon = [
            Prop::val("name", icon.clone()),
            Prop::val("size", icon_size(button).to_string()),
            class(format!("relative pointer-events-none {faint}")),
            Prop::flag("accent"),
        ];
        return em.upsert("icon", &part(button, "icon"), &icon);
    }
    let label = props.get("label").cloned().unwrap_or_default();
    let size = match props.get("size").map(String::as_str) {
        Some("sm") => "text-xs",
        Some("lg") => "text-base",
        Some("xl") => "text-xl",
        _ => "text-sm",
    };
    // Large ones stay larger than what a theme has for the others.
    let larger = if size == "text-base" || size == "text-xl" {
        size
    } else {
        ""
    };
    let look = format!(
        "relative {size} whitespace-nowrap pointer-events-none {} {larger}",
        label_skins(button)
    );
    let label = [Prop::val("content", label), class(look)];
    em.upsert("text", &part(button, "label"), &label)
}

/// It is round now, or not any more. What was in it before is drawn in another way. This is only for those with an icon
/// that says where they go.
pub fn redraw_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    if button.is_native {
        return native::draw(em, button);
    }
    match arrow(button) {
        Some(_) => {
            em.destroy("icon", &part(button, "icon"))?;
            if button.props.contains_key(GROUP_LINES) {
                em.destroy("view", &part(button, "line"))?;
            }
        }
        None => em.destroy("view", &part(button, "arrow"))?,
    }
    let class = [Prop::val("class", root_class(button))];
    em.patch_with("view", &look_part(button), &class, |em| {
        draw_inside(em, button)
    })
}

/// Its icon has another size now.
pub fn patch_icon<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    if button.is_native {
        return native::draw(em, button);
    }
    let class = Prop::val("class", root_class(button));
    em.patch("view", &look_part(button), &[class])?;
    if arrow(button).is_some() || !button.props.contains_key("icon") || sign_of(button).is_some() {
        return Ok(());
    }
    let size = Prop::val("size", icon_size(button).to_string());
    em.patch("icon", &part(button, "icon"), &[size])
}

pub fn patch_button<W: Write>(em: &mut Emitter<W>, button: &ControlState) -> io::Result<()> {
    if button.is_native {
        return native::draw(em, button);
    }
    let class = Prop::val("class", back_class(button));
    em.patch("view", &part(button, "back"), &[class])
}
