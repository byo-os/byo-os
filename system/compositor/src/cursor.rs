//! What the mouse pointer looks like: the `cursor` prop of what it is over, or of what
//! that is in.

use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::window::{
    CursorIcon, CursorOptions, CustomCursor, CustomCursorImage, PrimaryWindow, SystemCursorIcon,
};

use crate::buffer::{KnownImages, Picture};
use crate::events::drag::Drags;
use crate::id_map::IdMap;
use crate::props::view::ViewProps;
use crate::style::resolve_view_props;

#[derive(Debug, Clone, PartialEq)]
enum Cursor {
    Hidden,
    Icon(CursorIcon),
}

/// The names that CSS has.
fn system_icon(name: &str) -> Option<SystemCursorIcon> {
    use SystemCursorIcon as I;
    Some(match name {
        "default" => I::Default,
        "context-menu" => I::ContextMenu,
        "help" => I::Help,
        "pointer" => I::Pointer,
        "progress" => I::Progress,
        "wait" => I::Wait,
        "cell" => I::Cell,
        "crosshair" => I::Crosshair,
        "text" => I::Text,
        "vertical-text" => I::VerticalText,
        "alias" => I::Alias,
        "copy" => I::Copy,
        "move" => I::Move,
        "no-drop" => I::NoDrop,
        "not-allowed" => I::NotAllowed,
        "grab" => I::Grab,
        "grabbing" => I::Grabbing,
        "e-resize" => I::EResize,
        "n-resize" => I::NResize,
        "ne-resize" => I::NeResize,
        "nw-resize" => I::NwResize,
        "s-resize" => I::SResize,
        "se-resize" => I::SeResize,
        "sw-resize" => I::SwResize,
        "w-resize" => I::WResize,
        "ew-resize" => I::EwResize,
        "ns-resize" => I::NsResize,
        "nesw-resize" => I::NeswResize,
        "nwse-resize" => I::NwseResize,
        "col-resize" => I::ColResize,
        "row-resize" => I::RowResize,
        "all-scroll" => I::AllScroll,
        "zoom-in" => I::ZoomIn,
        "zoom-out" => I::ZoomOut,
        _ => return None,
    })
}

/// A name, `none`, or a buffer and which of its pixels points: `$buf(id) 4 5`.
fn parse(
    cursor: &str,
    ids: &IdMap,
    pictures: &Query<&Picture>,
    known: &mut KnownImages,
    images: &mut ResMut<Assets<Image>>,
) -> Option<Cursor> {
    if cursor == "none" {
        return Some(Cursor::Hidden);
    }
    let refs = byo::vars::scan(cursor);
    let Some(buffer) = refs.iter().find(|r| r.name == "buf") else {
        return system_icon(cursor).map(|icon| Cursor::Icon(icon.into()));
    };
    let picture = pictures.get(ids.get_entity(buffer.args.trim())?).ok()?;
    let mut hotspot = cursor[buffer.span.end..].split_whitespace();
    let mut hotspot = |size: u32| {
        let at: u32 = hotspot.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        at.min(size.saturating_sub(1)) as u16
    };
    let hotspot = (hotspot(picture.size.x), hotspot(picture.size.y));
    Some(Cursor::Icon(CursorIcon::Custom(CustomCursor::Image(
        CustomCursorImage {
            handle: known.handle(images, picture.small.as_ref()?),
            hotspot,
            ..default()
        },
    ))))
}

#[allow(clippy::too_many_arguments)]
pub fn update_cursor(
    mut commands: Commands,
    hover: Res<HoverMap>,
    ids: Res<IdMap>,
    views: Query<&ViewProps>,
    pictures: Query<&Picture>,
    mut known: Local<KnownImages>,
    mut images: ResMut<Assets<Image>>,
    parents: Query<&ChildOf>,
    drags: Res<Drags>,
    mut windows: Query<(Entity, Option<&CursorIcon>, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let Ok((window, icon, mut options)) = windows.single_mut() else {
        return;
    };
    // The one in front.
    let hits = hover.get(&PointerId::Mouse);
    let front = hits.and_then(|h| h.iter().min_by(|a, b| a.1.depth.total_cmp(&b.1.depth)));
    let mut entity = front.map(|(entity, _)| *entity);
    let dragged = entity.and_then(|e| drags.cursor(e));
    let mut cursor = dragged.map(|c| Cursor::Icon(c.into()));
    while cursor.is_none()
        && let Some(e) = entity
    {
        if let Ok(props) = views.get(e)
            && (props.cursor.is_some() || props.class.is_some())
            && let Some(name) = resolve_view_props(props).cursor
        {
            cursor = parse(&name, &ids, &pictures, &mut known, &mut images);
            break;
        }
        entity = parents.get(e).ok().map(|p| p.parent());
    }
    let cursor = cursor.unwrap_or(Cursor::Icon(SystemCursorIcon::Default.into()));
    let visible = cursor != Cursor::Hidden;
    if options.visible != visible {
        options.visible = visible;
    }
    if let Cursor::Icon(new) = cursor
        && icon != Some(&new)
    {
        commands.entity(window).insert(new);
    }
}
