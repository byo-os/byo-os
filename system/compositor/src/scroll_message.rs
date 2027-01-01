//! Scroll message handling — processes `.scroll-to` and `.scroll-by` messages.
//!
//! Messages are buffered in PreUpdate (by `process_commands`) and processed
//! in a PreUpdate system that runs after commands, so ScrollPosition state
//! is updated before the frame's tick.
//!
//! After layout (PostUpdate, after `UiSystems::Layout`), a follow-up system
//! keeps the position within bounds and emits `!scroll` events for entities that were scrolled programmatically,
//! so daemons (e.g. controls) can update scrollbar visuals.

use bevy::prelude::*;
use bevy::ui::{InlineDirection, OverflowAxis, ScrollPosition, UiGlobalTransform, UiSystems};
use byo::protocol::{EventKind, Prop};

use crate::events::config::EventSubscriptions;
use crate::events::engine::{EngineHandle, EngineInput};
use crate::events::observers::resolve_forward_target;
use crate::id_map::IdMap;
use crate::props::text::TextProps;
use crate::props::view::ViewProps;
use crate::resize;
use crate::scroll::{OverscrollState, ScrollPhysics, rubber_band};
use crate::text::caret_in_window;
use bevy::text::ComputedTextBlock;
use std::time::{Duration, Instant};

pub struct ScrollMessagePlugin;

impl Plugin for ScrollMessagePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ScrollMessage>()
            .init_resource::<PendingScrollEvents>()
            .add_systems(
                PreUpdate,
                process_scroll_messages.after(crate::commands::process_commands),
            )
            .add_message::<Reveal>()
            .add_systems(
                PostUpdate,
                (reveal, finish_scroll_messages)
                    .chain()
                    .after(UiSystems::PostLayout),
            );
    }
}

/// A buffered scroll message (`.scroll-to` or `.scroll-by`).
#[derive(Message)]
pub enum ScrollMessage {
    ScrollTo {
        target: String,
        x: Option<f32>,
        y: Option<f32>,
        /// When true, the scroll position came from an external source (e.g.
        /// a tap copy from another compositor). Don't emit a `!scroll` event
        /// back to the orchestrator to prevent feedback loops.
        external: bool,
        /// Raw overscroll overflow values (for external scroll sync).
        /// Applied as visual offset via rubber_band() → OverscrollState.
        overflow_x: Option<f32>,
        overflow_y: Option<f32>,
    },
    ScrollBy {
        target: String,
        dx: f32,
        dy: f32,
    },
}

/// A `.reveal` message, with its target, and a character if it is about that.
#[derive(Message, Clone)]
pub struct Reveal(pub String, pub Option<usize>);

/// How long one waits for something to be shown
const PATIENCE: Duration = Duration::from_secs(2);
/// How long something stays in sight while sizes still change, such as those of a window that opens
const SETTLES: Duration = Duration::from_millis(500);

/// What isn't done yet
struct Waiting {
    message: Reveal,
    since: Instant,
    /// Where all around it were scrolled to, once it has been in sight. If someone scrolls, it is over.
    left_at: Option<Vec<Vec2>>,
}

/// Scroll what an object is in as little as it takes to see it.
#[allow(
    clippy::too_many_arguments,
    reason = "all of them say where something is"
)]
fn reveal(
    mut messages: MessageReader<Reveal>,
    mut waiting: Local<Vec<Waiting>>,
    id_map: Res<IdMap>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    scrollable: Query<(&Node, &ScrollPosition)>,
    views: Query<&ViewProps>,
    parents: Query<&ChildOf>,
    texts: Query<(
        &TextProps,
        &ComputedTextBlock,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    mut pending: ResMut<PendingScrollEvents>,
    mut redraw: MessageWriter<bevy::window::RequestRedraw>,
) {
    let now = Instant::now();
    let mut all = std::mem::take(&mut *waiting);
    all.retain(|w| {
        let most = if w.left_at.is_some() {
            SETTLES
        } else {
            PATIENCE
        };
        now.duration_since(w.since) < most
    });
    for message in messages.read() {
        // A caret moves with every key, and only the last place counts.
        all.retain(|w| w.message.0 != message.0);
        all.push(Waiting {
            message: message.clone(),
            since: now,
            left_at: None,
        });
    }
    for mut this in all {
        let Reveal(target, index) = this.message.clone();
        let Some(entity) = id_map.get_entity(&target) else {
            continue;
        };
        let bounds = |entity| {
            let (node, transform) = nodes.get(entity).ok()?;
            let half = node.size() / 2.0;
            let [min, max] = [-half, half].map(|p| transform.transform_point2(p));
            // How large one of its own pixels is in the window, as a sheet can be made smaller to fit on a phone
            let zoom = Vec2::new(
                transform.matrix2.x_axis.length(),
                transform.matrix2.y_axis.length(),
            );
            let of_own = zoom.max(Vec2::splat(1e-3)) / node.inverse_scale_factor;
            Some((Rect::from_corners(min, max), of_own))
        };
        let Some((mut rect, _)) = bounds(entity) else {
            continue;
        };
        // In a window that has just been made, nothing has a size yet.
        let around = parents.iter_ancestors(entity);
        let mut around = around
            .filter(|a| scrollable.contains(*a))
            .filter_map(bounds);
        // A text without anything in it has no width, but a caret.
        let has_none = rect.is_empty() && index.is_none();
        if has_none || around.any(|(view, _)| view.is_empty()) {
            waiting.push(this);
            continue;
        }
        if let Some(index) = index
            && let Ok((props, block, node, transform)) = texts.get(entity)
        {
            let content = props.content.as_deref().unwrap_or_default();
            rect = caret_in_window(content, block, node, transform, (index, false));
        }
        let positions = || -> Vec<Vec2> {
            let all = parents.iter_ancestors(entity);
            all.filter_map(|a| scrollable.get(a).ok())
                .map(|(_, position)| position.0)
                .collect()
        };
        if this.left_at.as_ref().is_some_and(|old| *old != positions()) {
            continue;
        }
        let mut has_moved = false;
        for ancestor in parents.iter_ancestors(entity) {
            let Ok((node, position)) = scrollable.get(ancestor) else {
                continue;
            };
            let Some((mut view, of_own)) = bounds(ancestor) else {
                continue;
            };
            // What is below a keyboard on the screen can't be seen.
            let covered = views.get(ancestor).map_or(0.0, |v| v.safe.bottom());
            view.max.y = (view.max.y - covered * of_own.y).max(view.min.y);
            let along = |axis, start: f32, end: f32, view_start: f32, view_end: f32| match axis {
                OverflowAxis::Scroll if start < view_start => start - view_start,
                OverflowAxis::Scroll if end > view_end => (end - view_end).min(start - view_start),
                _ => 0.0,
            };
            let x = node.overflow.x;
            let delta = Vec2::new(
                // If it is too big, one sees where it begins.
                match node.direction {
                    InlineDirection::Ltr => {
                        along(x, rect.min.x, rect.max.x, view.min.x, view.max.x)
                    }
                    InlineDirection::Rtl => {
                        -along(x, -rect.max.x, -rect.min.x, -view.max.x, -view.min.x)
                    }
                },
                along(
                    node.overflow.y,
                    rect.min.y,
                    rect.max.y,
                    view.min.y,
                    view.max.y,
                ),
            );
            if delta != Vec2::ZERO {
                pending.0.push(PendingScroll {
                    entity: ancestor,
                    position: position.0 + from_start(node, delta / of_own),
                    notify: true,
                });
                rect = Rect::from_center_size(rect.center() - delta, rect.size());
                redraw.write(bevy::window::RequestRedraw);
                has_moved = true;
            }
        }
        // Where it gets to is only known in the next frame.
        this.left_at = (!has_moved).then(positions);
        waiting.push(this);
    }
}

/// What a view is scrolled by if the part of it that one sees moves so far
fn from_start(node: &Node, by: Vec2) -> Vec2 {
    match node.direction {
        InlineDirection::Ltr => by,
        InlineDirection::Rtl => Vec2::new(-by.x, by.y),
    }
}

/// Where a message wants an entity to be.
struct PendingScroll {
    entity: Entity,
    position: Vec2,
    /// Whether to tell its owner. Other compositors already did.
    notify: bool,
}

/// Entities that were scrolled by messages this frame.
#[derive(Resource, Default)]
struct PendingScrollEvents(Vec<PendingScroll>);

#[allow(clippy::too_many_arguments)]
fn process_scroll_messages(
    mut commands: Commands,
    mut messages: MessageReader<ScrollMessage>,
    id_map: Res<IdMap>,
    mut scroll_query: Query<(&mut ScrollPosition, &Node)>,
    views: Query<&ViewProps>,
    mut physics: ResMut<ScrollPhysics>,
    subs_query: Query<&EventSubscriptions>,
    mut pending: ResMut<PendingScrollEvents>,
    mut redraw: MessageWriter<bevy::window::RequestRedraw>,
) {
    let mut any = false;
    // Whoever scrolls something that is turned needn't know about it. Another compositor says what it has on its screen.
    let is_turned = |entity| views.get(entity).is_ok_and(|v| v.around.is_turned());

    for msg in messages.read() {
        let (entity, sx, sy, external, overflow_x, overflow_y) = match msg {
            ScrollMessage::ScrollTo {
                target,
                x,
                y,
                external,
                overflow_x,
                overflow_y,
            } => {
                let Some(entity) = id_map.get_entity(target) else {
                    continue;
                };
                let entity = resolve_scroll_entity(entity, target, &id_map, &subs_query);
                let Ok((sp, _)) = scroll_query.get(entity) else {
                    continue;
                };
                let (x, y) = match is_turned(entity) && !external {
                    true => (y, x),
                    false => (x, y),
                };
                (
                    entity,
                    x.unwrap_or(sp.x),
                    y.unwrap_or(sp.y),
                    *external,
                    *overflow_x,
                    *overflow_y,
                )
            }
            ScrollMessage::ScrollBy { target, dx, dy } => {
                let Some(entity) = id_map.get_entity(target) else {
                    continue;
                };
                let entity = resolve_scroll_entity(entity, target, &id_map, &subs_query);
                let Ok((sp, _)) = scroll_query.get(entity) else {
                    continue;
                };
                let (dx, dy) = match is_turned(entity) {
                    true => (dy, dx),
                    false => (dx, dy),
                };
                (entity, sp.x + dx, sp.y + dy, false, None, None)
            }
        };

        if let Ok((mut sp, node)) = scroll_query.get_mut(entity) {
            // The bounds aren't known before layout, because the content may
            // have grown in the same frame.
            sp.x = sx;
            sp.y = sy;
            physics.stop(entity);
            pending.0.push(PendingScroll {
                entity,
                position: Vec2::new(sx, sy),
                notify: !external,
            });
            // Apply overscroll visual offset if provided (from tap sync).
            if overflow_x.is_some() || overflow_y.is_some() {
                let ox = overflow_x
                    .map(|v| -rubber_band(v as f64) as f32)
                    .unwrap_or(0.0);
                let oy = overflow_y
                    .map(|v| -rubber_band(v as f64) as f32)
                    .unwrap_or(0.0);
                commands.entity(entity).insert(OverscrollState {
                    offset_x: from_start(node, Vec2::new(ox, 0.0)).x,
                    offset_y: oy,
                    external: true,
                });
            }

            any = true;
        }
    }

    if any {
        redraw.write(bevy::window::RequestRedraw);
    }
}

/// PostUpdate system: put what messages scrolled within the bounds that layout
/// found, and emit `!scroll` events for it.
///
/// Axes that the app controls with `scroll-x` or `scroll-y` stay where they are.
/// Their event says where the message wanted them.
fn finish_scroll_messages(
    mut pending: ResMut<PendingScrollEvents>,
    id_map: Res<IdMap>,
    engine: Res<EngineHandle>,
    mut query: Query<(&ComputedNode, &mut ScrollPosition, Option<&ViewProps>)>,
) {
    let mut done = Vec::new();
    // Only the last message for each matters.
    for scroll in pending.0.drain(..).rev() {
        if done.contains(&scroll.entity) {
            continue;
        }
        done.push(scroll.entity);
        let Ok((computed, mut position, props)) = query.get_mut(scroll.entity) else {
            continue;
        };
        let (vw, vh, cw, ch) = resize::compute_dimensions(computed);
        let max = Vec2::new((cw - vw) as f32, (ch - vh) as f32).max(Vec2::ZERO);
        let wanted = scroll.position.clamp(Vec2::ZERO, max);
        let mut allowed = wanted;
        if let Some(props) = props {
            let props = crate::style::resolve_view_props(props);
            allowed.x = props.scroll_x.unwrap_or(allowed.x);
            allowed.y = props.scroll_y.unwrap_or(allowed.y);
        }
        if position.0 != allowed {
            position.0 = allowed;
        }

        let Some(byo_id) = id_map.get_id(scroll.entity) else {
            continue;
        };
        if scroll.notify {
            let all = [
                ("scroll-x", wanted.x as f64),
                ("scroll-y", wanted.y as f64),
                ("content-width", cw),
                ("content-height", ch),
                ("viewport-width", vw),
                ("viewport-height", vh),
            ];
            let mut said: Vec<_> = all.map(|(k, v)| Prop::val(k, format!("{v:.1}"))).into();
            said.extend(props.map_or_default(|p| p.around.lines()).props());
            engine.send(EngineInput::Direct {
                kind: EventKind::Scroll,
                id: byo_id.to_owned(),
                props: said,
            });
        }
    }
}

/// If `entity` has a scroll `forward()` target in its `EventSubscriptions`,
/// resolve to that entity instead.
///
/// This handles tap copies that target the scroll-view root (which has
/// `events="scroll forward(viewport)"`) — the scroll position lives on the
/// viewport, not the root.
fn resolve_scroll_entity(
    entity: Entity,
    target_byo_id: &str,
    id_map: &IdMap,
    subs_query: &Query<&EventSubscriptions>,
) -> Entity {
    if let Ok(subs) = subs_query.get(entity)
        && let Some(sub) = subs.get(&EventKind::Scroll)
        && let Some(ref fwd_id) = sub.forward_target
        && let Some(fwd_entity) = resolve_forward_target(fwd_id, target_byo_id, id_map)
    {
        return fwd_entity;
    }
    entity
}
