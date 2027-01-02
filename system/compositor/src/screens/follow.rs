//! Views at the top level that stay at a caret in a text with `at-text`, such as the handles of what fingers have selected.
//! Whatever scrolls or moves the text takes them along in the same frame. See “At a caret” in `TEXT.md`.

use bevy::ecs::entity::EntityHashMap;
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::text::{ComputedTextBlock, Writing};
use bevy::ui::{CalculatedClip, UiGlobalTransform};

use super::plane::{OnAllScreens, space};
use super::{BEYOND, Screens};
use crate::events::seat::relative_to;
use crate::id_map::IdMap;
use crate::props::text::TextProps;
use crate::props::view::ViewProps;
use crate::render::group::clipped;
use crate::text::caret_in_window;
use crate::tree::ByoNode;

/// How far the caret can be outside of what one sees, as it is between two letters, in physical pixels
const OUTSIDE: f32 = 3.0;

/// Where layout has put what follows a text, and where it is shown
#[derive(Resource, Default)]
pub struct Followed(EntityHashMap<(Affine2, Affine2)>);

/// PostUpdate system: put everything back to where Bevy expects it, see `unshift`.
pub fn unfollow(followed: Res<Followed>, mut nodes: Query<&mut UiGlobalTransform>) {
    for (entity, (original, _)) in &followed.0 {
        if let Ok(mut transform) = nodes.get_mut(*entity) {
            *transform.bypass_change_detection() = (*original).into();
        }
    }
}

type Text = (
    &'static TextProps,
    &'static ComputedTextBlock,
    &'static ComputedNode,
    &'static UiGlobalTransform,
    Option<&'static CalculatedClip>,
    Option<&'static InheritedVisibility>,
);

/// PostUpdate system: move views with `at-text` there, once it is known where the letters are.
pub fn follow(
    screens: Res<Screens>,
    ids: Res<IdMap>,
    roots: Query<(Entity, &ViewProps, &ByoNode, Has<OnAllScreens>), (With<Node>, Without<ChildOf>)>,
    children: Query<&Children>,
    mut nodes: ParamSet<(Query<Text>, Query<&mut UiGlobalTransform>)>,
    mut followed: ResMut<Followed>,
) {
    let mut old = std::mem::take(&mut followed.0);
    for (root, view, node, is_everywhere) in &roots {
        let Some(text) = view.at_text.as_deref() else {
            continue;
        };
        // Nobody can find out with this where the texts of others are.
        let owner = node.id.as_deref().unwrap_or_default();
        let id = relative_to(owner, text);
        let client = |id: &str| id.split_once(':').map(|(client, _)| client.to_owned());
        let text = ids.get_entity(&id).filter(|_| client(&id) == client(owner));
        let caret = (view.at_index.unwrap_or(0) as usize, view.at_upstream);
        let texts = nodes.p0();
        let place = text
            .and_then(|e| texts.get(e).ok())
            .and_then(|t| place(t, caret, view.at_start));
        let corner = screens.plane().map_or(Vec2::ZERO, |plane| {
            space(&screens, plane, Some(node), (Some(view), is_everywhere)).min
        });
        let by = place.map_or(Vec2::splat(-BEYOND), |place| place - corner);
        let mut transforms = nodes.p1();
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok(mut transform) = transforms.get_mut(entity) else {
                continue;
            };
            let original = Affine2::from(*transform);
            let mut new = original;
            new.translation += by;
            let is_still = old.remove(&entity).is_some_and(|(_, shown)| shown == new);
            match is_still {
                true => *transform.bypass_change_detection() = new.into(),
                false => *transform = new.into(),
            }
            followed.0.insert(entity, (original, new));
        }
    }
    let mut transforms = nodes.p1();
    for entity in old.into_keys() {
        // It doesn't follow anything any more.
        if let Ok(mut transform) = transforms.get_mut(entity) {
            transform.set_changed();
        }
    }
}

/// Where a line ends at a caret: below it, or next to it if lines go down. With `at_start`, it is the other side. `None` if one
/// can't see the caret.
fn place(
    (props, block, node, transform, clip, visibility): (
        &TextProps,
        &ComputedTextBlock,
        &ComputedNode,
        &UiGlobalTransform,
        Option<&CalculatedClip>,
        Option<&InheritedVisibility>,
    ),
    caret: (usize, bool),
    at_start: bool,
) -> Option<Vec2> {
    if visibility.is_some_and(|v| !v.get()) || node.size() == Vec2::ZERO {
        return None;
    }
    let content = props.content.as_deref().unwrap_or_default();
    let rect = caret_in_window(content, block, node, transform, caret);
    let middle = rect.center();
    let seen = clipped(rect.inflate(OUTSIDE), clip);
    if seen.is_empty() {
        return None;
    }
    // Half of a line at the edge is enough.
    let writing = block.place.writing;
    let is_vertical = writing.is_vertical();
    let (whole, part) = match is_vertical {
        true => (rect.width(), seen.width()),
        false => (rect.height(), seen.height()),
    };
    if part < whole / 2.0 {
        return None;
    }
    Some(match (writing, at_start) {
        (Writing::Horizontal, false) => Vec2::new(middle.x, rect.max.y),
        (Writing::Horizontal, true) => Vec2::new(middle.x, rect.min.y),
        (Writing::VerticalRl, false) | (Writing::VerticalLr, true) => {
            Vec2::new(rect.min.x, middle.y)
        }
        (Writing::VerticalLr, false) | (Writing::VerticalRl, true) => {
            Vec2::new(rect.max.x, middle.y)
        }
    })
}
