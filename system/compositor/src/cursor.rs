//! What the mouse pointer looks like: the `cursor` prop of what it is over, or of what
//! that is in. Its shapes are ours, from `byo-pointers`. It grows when someone shakes it, to be found.
//! In a window that stands for a phone, it is round, as it is a finger there.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::window::{
    CursorIcon, CursorMoved, CursorOptions, CustomCursor, CustomCursorImage, PrimaryWindow,
    RawHandleWrapper, RequestRedraw, SystemCursorIcon,
};
use byo_pointers::Look;
use raw_window_handle::RawWindowHandle;

use crate::buffer::{KnownImages, Picture};
use crate::events::drag::Drags;
use crate::events::engine::CaptureState;
use crate::events::observers::pointer_id_to_i64;
use crate::id_map::IdMap;
use crate::props::view::ViewProps;
use crate::scale;
use crate::screens::{RemoteHand, Screens, window_of_mouse};
use crate::style::resolve_view_props;
use crate::style::theme::{AppearanceProps, Made};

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

/// How much smaller the pointers of programs have to be. They draw them for the whole scale that they
/// are told, but the size of the UI is not that of pointers. Each pixel of the UI is `zoom` of the window.
fn shrinking(window: &Window, zoom: f32) -> f32 {
    let resolution = &window.resolution;
    match resolution.scale_factor_override() {
        Some(shown) => (resolution.base_scale_factor() / scale::whole(shown / zoom)).min(1.0),
        None => 1.0,
    }
}

/// A picture of a pointer in another size, and where it points then
fn resized(image: &Image, hotspot: (u16, u16), by: f32) -> Option<(Image, (u16, u16))> {
    let old = image.size();
    let size = (old.as_vec2() * by).round().as_uvec2().max(UVec2::ONE);
    let mut pixels = ::image::RgbaImage::from_raw(old.x, old.y, image.data.clone()?)?;
    // What can't be seen has no color to mix with.
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for color in &mut pixel.0[..3] {
            *color = (u32::from(*color) * alpha / 255) as u8;
        }
    }
    let filter = ::image::imageops::FilterType::Triangle;
    let mut pixels = ::image::imageops::resize(&pixels, size.x, size.y, filter);
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]).max(1);
        for color in &mut pixel.0[..3] {
            *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
        }
    }
    let mut new = image.clone();
    new.texture_descriptor.size.width = size.x;
    new.texture_descriptor.size.height = size.y;
    new.data = Some(pixels.into_raw());
    let place = |at: u16, size: u32| {
        let at = (f32::from(at) * by).round() as u32;
        at.min(size - 1) as u16
    };
    Some((new, (place(hotspot.0, size.x), place(hotspot.1, size.y))))
}

/// A name, `none`, or a buffer and which of its pixels points: `$buf(id) 4 5`. `shrinking` is for
/// the picture in a buffer.
fn parse(
    cursor: &str,
    ids: &IdMap,
    pictures: &Query<&Picture>,
    shrinking: f32,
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
    let small = picture.small.as_ref()?;
    let other = (shrinking < 1.0).then(|| resized(small, hotspot, shrinking));
    let (image, hotspot) = match other.flatten() {
        Some((image, hotspot)) => (known.handle(images, &image), hotspot),
        None => (known.handle(images, small), hotspot),
    };
    Some(Cursor::Icon(CursorIcon::Custom(CustomCursor::Image(
        CustomCursorImage {
            handle: image,
            hotspot,
            ..default()
        },
    ))))
}

/// How much larger it is when it has been shaken
const GROWN: f32 = 4.0;

/// How many sizes it has on the way there
const STEPS: f32 = 12.0;

/// How often one has to turn around, within what time, and how far one has to go in between
const TURNS: usize = 4;
const SHAKE: Duration = Duration::from_millis(650);
const STROKE: f32 = 30.0;

/// How long it stays large when nobody shakes it any more
const REST: Duration = Duration::from_millis(350);

/// How many pictures there are of what turns, and how many of them in a second
const RING: f32 = 24.0;
const SPEED: f32 = 1.0;

/// Whether someone moves the pointer back and forth
#[derive(Debug, Default)]
pub struct Shaking {
    /// When it turned around
    turns: VecDeque<Duration>,
    is_right: bool,
    /// The place that is furthest in that direction
    furthest: f32,
    /// How large it is, from 0 to 1
    grown: f32,
    last: Duration,
}

impl Shaking {
    pub fn moved(&mut self, x: f32, now: Duration) {
        let further = if self.is_right {
            x - self.furthest
        } else {
            self.furthest - x
        };
        if further >= 0.0 {
            self.furthest = x;
        } else if further < -STROKE {
            self.is_right = !self.is_right;
            self.furthest = x;
            self.turns.push_back(now);
        }
        while self
            .turns
            .front()
            .is_some_and(|t| now.saturating_sub(*t) > SHAKE)
        {
            self.turns.pop_front();
        }
        if self.turns.len() >= TURNS {
            self.last = now;
        }
    }

    /// Whether it was shaken when it moved last
    pub fn is_shaken(&self) -> bool {
        self.turns.len() >= TURNS
    }

    /// Returns how much larger it is, and whether that is still changing.
    fn grow(&mut self, now: Duration, passed: Duration) -> (f32, bool) {
        let is_shaken = !self.last.is_zero() && now.saturating_sub(self.last) < REST;
        let target = f32::from(u8::from(is_shaken));
        self.grown += (target - self.grown) * (1.0 - (-passed.as_secs_f32() * 14.0).exp());
        if (target - self.grown).abs() < 0.5 / STEPS {
            self.grown = target;
        }
        let step = (self.grown * STEPS).round() / STEPS;
        (1.0 + (GROWN - 1.0) * step, is_shaken || self.grown > 0.0)
    }
}

/// Which picture: the shape, how large it is, and how far it has turned
type Key = (&'static str, u32, u32);

/// The pictures of our shapes
#[derive(Default)]
struct Shapes {
    look: Look,
    /// See [`takes_multiplied`].
    is_multiplied: bool,
    made: HashMap<Key, (Handle<Image>, (u16, u16))>,
}

impl Shapes {
    fn icon(&mut self, key: Key, images: &mut Assets<Image>) -> Option<CursorIcon> {
        let (name, scale, turn) = key;
        // Those that are large are only there for a moment.
        if self.made.len() > 200 {
            self.made.clear();
        }
        if !self.made.contains_key(&key) {
            let scale = scale as f32 / 100.0;
            let picture = byo_pointers::draw(name, scale, &self.look, turn as f32 / RING)?;
            let mut pixels = picture.pixels;
            // Others multiply them by alpha again.
            let all = pixels.as_chunks_mut::<4>().0.iter_mut();
            for pixel in all.filter(|_| !self.is_multiplied) {
                let alpha = u32::from(pixel[3]).max(1);
                for color in &mut pixel[..3] {
                    *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
                }
            }
            let size = wgpu_types::Extent3d {
                width: picture.width,
                height: picture.height,
                ..default()
            };
            let image = Image::new(
                size,
                wgpu_types::TextureDimension::D2,
                pixels,
                wgpu_types::TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::MAIN_WORLD,
            );
            let (x, y) = picture.hotspot;
            self.made
                .insert(key, (images.add(image), (x as u16, y as u16)));
        }
        let (handle, hotspot) = self.made.get(&key)?.clone();
        let image = CustomCursorImage {
            handle,
            hotspot,
            ..default()
        };
        Some(CursorIcon::Custom(CustomCursor::Image(image)))
    }
}

/// Whether pictures of pointers need colors that are multiplied by alpha already. X11 and AppKit
/// expect that, and winit gives them the pixels as they are. Otherwise, edges are too bright.
fn takes_multiplied(window: RawWindowHandle) -> bool {
    matches!(
        window,
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::AppKit(_)
    )
}

/// The name of one of ours for a cursor of the system
fn name_of(icon: SystemCursorIcon) -> &'static str {
    use SystemCursorIcon as I;
    match icon {
        I::ContextMenu => "context-menu",
        I::Help => "help",
        I::Pointer => "pointer",
        I::Progress => "progress",
        I::Wait => "wait",
        I::Cell => "cell",
        I::Crosshair => "crosshair",
        I::Text => "text",
        I::VerticalText => "vertical-text",
        I::Alias => "alias",
        I::Copy => "copy",
        I::NoDrop => "no-drop",
        I::NotAllowed => "not-allowed",
        I::Grab => "grab",
        I::Grabbing => "grabbing",
        I::EResize | I::WResize | I::EwResize => "ew-resize",
        I::NResize | I::SResize | I::NsResize => "ns-resize",
        I::NeResize | I::SwResize | I::NeswResize => "nesw-resize",
        I::NwResize | I::SeResize | I::NwseResize => "nwse-resize",
        I::ColResize => "col-resize",
        I::RowResize => "row-resize",
        I::Move | I::AllScroll => "all-scroll",
        I::ZoomIn => "zoom-in",
        I::ZoomOut => "zoom-out",
        _ => "default",
    }
}

/// What the pointer looks like now, in CSS. Those who show screens elsewhere have one of their own.
#[derive(Resource, PartialEq)]
pub struct Shown(pub &'static str);

/// How pointers should look
#[derive(SystemParam)]
pub struct Pointers<'w, 's> {
    appearances: Query<'w, 's, (&'static AppearanceProps, &'static Made)>,
    moves: MessageReader<'w, 's, CursorMoved>,
    handles: Query<'w, 's, &'static RawHandleWrapper, With<PrimaryWindow>>,
    time: Res<'w, Time<Real>>,
    redraw: MessageWriter<'w, RequestRedraw>,
    shapes: Local<'s, Shapes>,
    shaking: Local<'s, Shaking>,
}

impl Pointers<'_, '_> {
    fn icon(
        &mut self,
        icon: CursorIcon,
        is_finger: bool,
        density: f32,
        images: &mut Assets<Image>,
    ) -> CursorIcon {
        let last = self.appearances.iter().max_by_key(|(_, made)| made.0);
        let props = last.map(|(props, _)| props.clone()).unwrap_or_default();
        let now = self.time.elapsed();
        for moved in self.moves.read() {
            self.shaking.moved(moved.position.x, now);
        }
        let (mut larger, is_moving) = self.shaking.grow(now, self.time.delta());
        // Fingers go back and forth to scroll and to write, and nobody loses them.
        if is_finger || props.pointer_shake.as_deref() == Some("off") {
            larger = 1.0;
        } else if is_moving {
            self.redraw.write(RequestRedraw);
        }
        let name = match icon {
            _ if is_finger => byo_pointers::FINGER,
            CursorIcon::System(_)
                if props.pointer_theme.as_deref() == Some("system") && larger == 1.0 =>
            {
                return icon;
            }
            CursorIcon::System(icon) => name_of(icon),
            // Those of programs only have one size.
            _ if larger == 1.0 => return icon,
            _ => "default",
        };
        let look = props.pointer_color.map_or_else(Look::default, |color| {
            let color = color.0.to_srgba();
            Look::colored([color.red, color.green, color.blue])
        });
        let handle = self.handles.single().map(|h| h.get_window_handle());
        let is_multiplied = handle.is_ok_and(takes_multiplied);
        if self.shapes.look != look || self.shapes.is_multiplied != is_multiplied {
            *self.shapes = Shapes {
                look,
                is_multiplied,
                ..default()
            };
        }
        let mut turn = 0;
        if byo_pointers::is_animated(name) {
            turn = (now.as_secs_f32() * SPEED * RING) as u32 % RING as u32;
            self.redraw.write(RequestRedraw);
        }
        let size = props.pointer_size.unwrap_or(1.0).clamp(0.5, 4.0);
        // Otherwise, they would be too large there.
        #[cfg(target_os = "macos")]
        let density = match crate::cursor_mac::set_density(density) {
            true => density,
            false => 1.0,
        };
        let scale = (size * larger * density * 100.0).round() as u32;
        self.shapes
            .icon((name, scale, turn), images)
            .unwrap_or(icon)
    }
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
    (drags, captures, screens): (Res<Drags>, Res<CaptureState>, Option<Res<Screens>>),
    buttons: Res<ButtonInput<MouseButton>>,
    mut pressed: Local<Option<Entity>>,
    mut pointers: Pointers,
    mut windows: Query<(
        Entity,
        &Window,
        Option<&CursorIcon>,
        &mut CursorOptions,
        Has<PrimaryWindow>,
    )>,
    mut shown: Option<ResMut<Shown>>,
    hand: Option<Res<RemoteHand>>,
) {
    let all = windows
        .iter()
        .map(|(e, window, .., is_main)| (e, window, is_main));
    let found = window_of_mouse(all).and_then(|w| windows.get_mut(w).ok());
    // The one in front.
    let hits = hover.get(&PointerId::Mouse);
    let front = hits.and_then(|h| h.iter().min_by(|a, b| a.1.depth.total_cmp(&b.1.depth)));
    let mut entity = front.map(|(entity, _)| *entity);
    let dragged = entity.and_then(|e| drags.cursor(e));
    let mut cursor = dragged.map(|c| Cursor::Icon(c.into()));
    // While someone holds on to something, such as the edge of a window, the pointer looks like
    // there, wherever it is.
    let is_held = captures.get(pointer_id_to_i64(&PointerId::Mouse)).is_some();
    if !is_held && buttons.get_just_pressed().next().is_some() {
        *pressed = entity;
    }
    if let Some(held) = pressed.filter(|e| is_held && parents.contains(*e)) {
        entity = Some(held);
    }
    while cursor.is_none()
        && let Some(e) = entity
    {
        if let Ok(props) = views.get(e)
            && (props.cursor.is_some() || props.class.is_some())
            && let Some(name) = resolve_view_props(props).cursor
        {
            let by = found.as_ref().map_or(1.0, |w| {
                let zoom = screens.as_ref().map_or(1.0, |s| s.zoom_of(w.0));
                shrinking(w.1, zoom)
            });
            cursor = parse(&name, &ids, &pictures, by, &mut known, &mut images);
            break;
        }
        entity = parents.get(e).ok().map(|p| p.parent());
    }
    let cursor = cursor.unwrap_or(Cursor::Icon(SystemCursorIcon::Default.into()));
    if let Some(shown) = &mut shown {
        shown.set_if_neq(Shown(match &cursor {
            Cursor::Hidden => "none",
            Cursor::Icon(CursorIcon::System(icon)) => name_of(*icon),
            Cursor::Icon(_) => "custom",
        }));
    }
    let Some((in_window, window, icon, mut options, _)) = found else {
        return;
    };
    let is_ours = hand.is_some_and(|h| h.is_drawn);
    let visible = cursor != Cursor::Hidden && !is_ours;
    if options.visible != visible {
        options.visible = visible;
    }
    if let Cursor::Icon(new) = cursor {
        // Pointers have a size of their own, whatever that of the rest is.
        let density = window.resolution.base_scale_factor();
        let phone = |s: &Res<Screens>| s.is_simulated_phone(in_window, window);
        let is_finger = screens.as_ref().is_some_and(phone);
        let new = pointers.icon(new, is_finger, density, &mut images);
        if icon != Some(&new) {
            commands.entity(in_window).insert(new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_of_programs_keep_their_size() {
        let mut window = Window::default();
        assert_eq!(shrinking(&window, 1.0), 1.0);
        let resolution = &mut window.resolution;
        resolution.set_scale_factor_override(Some(1.5));
        assert_eq!(shrinking(&window, 1.0), 0.5);
        window.resolution.set_scale_factor_override(Some(2.0));
        assert_eq!(shrinking(&window, 2.0), 1.0);
        window.resolution.set_scale_factor_override(Some(0.75));
        assert_eq!(shrinking(&window, 1.0), 1.0);

        let extent = wgpu_types::Extent3d {
            width: 4,
            height: 2,
            ..default()
        };
        let image = Image::new(
            extent,
            wgpu_types::TextureDimension::D2,
            [200, 100, 0, 255].repeat(8),
            wgpu_types::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::MAIN_WORLD,
        );
        let (new, hotspot) = resized(&image, (3, 1), 0.5).unwrap();
        assert_eq!((new.size(), hotspot), (UVec2::new(2, 1), (1, 0)));
        assert_eq!(new.data.unwrap(), [200, 100, 0, 255].repeat(2));
    }

    #[test]
    fn shaking() {
        let ms = Duration::from_millis;
        let mut s = Shaking::default();
        // Once to the right, and slowly back and forth
        for i in 0..100 {
            s.moved(i as f32 * 10.0, ms(1000 + i * 4));
        }
        for i in 0..10 {
            s.moved((i % 2) as f32 * 100.0, ms(2000 + i * 400));
        }
        assert_eq!(s.grow(ms(6000), ms(16)), (1.0, false));
        // Trembling isn't that, either.
        for i in 0..50 {
            s.moved(500.0 + (i % 2) as f32 * 9.0, ms(7000 + i * 20));
        }
        assert_eq!(s.grow(ms(8000), ms(16)), (1.0, false));
        for i in 0..8 {
            s.moved(500.0 + (i % 2) as f32 * 90.0, ms(9000 + i * 90));
        }
        let sizes: Vec<_> = (0..20)
            .map(|i| s.grow(ms(9640 + i * 16), ms(16)).0)
            .collect();
        assert!(
            sizes.is_sorted() && sizes[1] < 3.0 && sizes[19] == GROWN,
            "{sizes:?}"
        );
        let sizes: Vec<_> = (0..40)
            .map(|i| s.grow(ms(10_100 + i * 16), ms(16)).0)
            .collect();
        assert!(sizes[1] > 2.0 && sizes[39] == 1.0, "{sizes:?}");
    }

    #[test]
    fn edges_are_as_each_system_wants_them() {
        use raw_window_handle::{AppKitWindowHandle, WaylandWindowHandle, XlibWindowHandle};
        let some = std::ptr::NonNull::dangling();
        assert!(takes_multiplied(AppKitWindowHandle::new(some).into()));
        assert!(takes_multiplied(XlibWindowHandle::new(1).into()));
        assert!(!takes_multiplied(WaylandWindowHandle::new(some).into()));
    }
}
