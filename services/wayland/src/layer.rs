//! Panels, launchers, wallpapers and notifications: surfaces that say at which edge of the
//! screen they want to be, instead of having a window.
//!
//! Space that they want for themselves is asked for with a `reserve` object, which the window
//! daemon looks at.

use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Anchor, ExclusiveZone, KeyboardInteractivity, Layer, LayerSurface, LayerSurfaceCachedState,
    LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;

use crate::out::length;
use crate::root::Role;
use crate::state::State;

/// Where a layer is among the windows, which have orders from 1000 on.
pub fn order(layer: Layer) -> &'static str {
    match layer {
        Layer::Background => "-500",
        Layer::Bottom => "-100",
        Layer::Top => "500000",
        Layer::Overlay => "900000",
    }
}

fn state_of(surface: &WlSurface) -> LayerSurfaceCachedState {
    let mut state = with_states(surface, |states| {
        *states
            .cached_state
            .get::<LayerSurfaceCachedState>()
            .current()
    });
    // Clients can say anything.
    let limit = |v: &mut i32| *v = (*v).clamp(-MOST, MOST);
    let margin = &mut state.margin;
    let numbers = [
        &mut margin.left,
        &mut margin.top,
        &mut margin.right,
        &mut margin.bottom,
        &mut state.size.w,
        &mut state.size.h,
    ];
    numbers.into_iter().for_each(limit);
    if let ExclusiveZone::Exclusive(size) = &mut state.exclusive_zone {
        *size = (*size).min(MOST as u32);
    }
    state
}

/// No screen is that large.
const MOST: i32 = 1 << 20;

pub fn layer_of(surface: &WlSurface) -> Layer {
    state_of(surface).layer
}

pub fn takes_keys(surface: &WlSurface) -> bool {
    state_of(surface).keyboard_interactivity != KeyboardInteractivity::None
}

/// The next commit is like the first one.
pub fn reset(surface: &WlSurface) {
    with_states(surface, |states| {
        let data = states.data_map.get::<LayerSurfaceData>();
        if let Some(mut data) = data.and_then(|d| d.lock().ok()) {
            data.initial_configure_sent = false;
        }
    });
}

/// Whether it gets the keyboard as soon as it is there.
pub fn wants_focus(surface: &WlSurface) -> bool {
    let state = state_of(surface);
    state.keyboard_interactivity == KeyboardInteractivity::Exclusive
        && matches!(state.layer, Layer::Top | Layer::Overlay)
}

/// Where to put something, and how large it should be.
fn place(
    state: &LayerSurfaceCachedState,
    screen: Size<i32, Logical>,
    free: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let area = match state.exclusive_zone {
        ExclusiveZone::DontCare => Rectangle::from_size(screen),
        _ => free,
    };
    let (anchor, margin) = (state.anchor, state.margin);
    let along = |start: i32, length: i32, size: i32, is_start, is_end, before: i32, after: i32| {
        // Without a size, it fills what is there.
        let size = if size == 0 {
            (length - before - after).max(1)
        } else {
            size
        };
        let at = match (is_start, is_end) {
            (true, false) => start + before,
            (false, true) => start + length - size - after,
            _ => start + (length - size) / 2,
        };
        (at, size)
    };
    let has = |edge| anchor.contains(edge);
    let (x, w) = along(
        area.loc.x,
        area.size.w,
        state.size.w,
        has(Anchor::LEFT),
        has(Anchor::RIGHT),
        margin.left,
        margin.right,
    );
    let (y, h) = along(
        area.loc.y,
        area.size.h,
        state.size.h,
        has(Anchor::TOP),
        has(Anchor::BOTTOM),
        margin.top,
        margin.bottom,
    );
    Rectangle::new((x, y).into(), (w, h).into())
}

/// What is left if something keeps an edge for itself.
fn reserve(state: &LayerSurfaceCachedState, free: &mut Rectangle<i32, Logical>) {
    let ExclusiveZone::Exclusive(size) = state.exclusive_zone else {
        return;
    };
    let (anchor, margin) = (state.anchor, state.margin);
    let sides = Anchor::LEFT | Anchor::RIGHT;
    let ends = Anchor::TOP | Anchor::BOTTOM;
    // It is at one edge, and may reach from one end of that to the other.
    let is_at = |edge, across| anchor == edge || anchor == edge | across;
    let size = size as i32;
    if is_at(Anchor::TOP, sides) {
        free.loc.y += size + margin.top;
        free.size.h -= size + margin.top;
    } else if is_at(Anchor::BOTTOM, sides) {
        free.size.h -= size + margin.bottom;
    } else if is_at(Anchor::LEFT, ends) {
        free.loc.x += size + margin.left;
        free.size.w -= size + margin.left;
    } else if is_at(Anchor::RIGHT, ends) {
        free.size.w -= size + margin.right;
    }
    free.size.w = free.size.w.max(1);
    free.size.h = free.size.h.max(1);
}

impl State {
    /// Put everything where it should be. The first configure is the answer to the first
    /// commit, which was that of `committed`.
    pub fn arrange_layers(&mut self, committed: Option<&WlSurface>) {
        let screen = self.screen.to_i32_round();
        let mut free = Rectangle::from_size(screen);
        let mut layers: Vec<_> = self
            .roots
            .iter()
            .filter_map(|r| match &r.role {
                Role::Layer(layer) => {
                    Some((r.id.clone(), layer.clone(), state_of(layer.wl_surface())))
                }
                _ => None,
            })
            .collect();
        // Those that keep space for themselves first, and those in front before others.
        layers.sort_by_key(|(_, _, state)| {
            let keeps = matches!(state.exclusive_zone, ExclusiveZone::Exclusive(_));
            (!keeps, std::cmp::Reverse(state.layer as u32))
        });
        for (id, layer, state) in layers {
            let surface = layer.wl_surface();
            let is_configured = with_states(surface, |states| {
                let data = states.data_map.get::<LayerSurfaceData>();
                let data = data.and_then(|d| d.lock().ok());
                data.is_some_and(|d| d.initial_configure_sent)
            });
            let is_committed = committed == Some(surface);
            if !is_configured && !is_committed {
                continue;
            }
            let rect = place(&state, screen, free);
            layer.with_pending_state(|s| s.size = Some(rect.size));
            if is_configured {
                layer.send_pending_configure();
            } else {
                layer.send_configure();
            }
            let Some(root) = self.root(&id) else {
                continue;
            };
            let is_moved = root.at != rect.loc.to_f64();
            root.at = rect.loc.to_f64();
            if root.is_mapped || is_committed {
                reserve(&state, &mut free);
            }
            if is_moved && root.is_mapped && !is_committed {
                self.refresh(&id);
            }
        }
        if free == self.free {
            return;
        }
        self.free = free;
        let (left, top) = (free.loc.x, free.loc.y);
        let right = screen.w - free.size.w - left;
        let bottom = screen.h - free.size.h - top;
        let sides = [
            ("left", left),
            ("top", top),
            ("right", right),
            ("bottom", bottom),
        ];
        let sides = sides.map(|(name, size)| length(name, size as f64));
        self.out.batch(|em| em.upsert("reserve", "panels", &sides));
    }
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell
    }

    fn new_layer_surface(
        &mut self,
        surface: LayerSurface,
        _: Option<WlOutput>,
        _: Layer,
        _namespace: String,
    ) {
        let wl_surface = surface.wl_surface().clone();
        self.add_root(Role::Layer(surface), wl_surface);
    }

    fn new_popup(&mut self, parent: LayerSurface, popup: PopupSurface) {
        let parent = self.id_of(parent.wl_surface());
        if let Some(root) = self.root_of(popup.wl_surface()) {
            root.parent = parent;
        }
        // Now it is known where on the screen it is.
        let positioner = popup.with_pending_state(|state| state.positioner);
        self.move_popup(&popup, positioner);
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        self.remove_root(surface.wl_surface());
        self.arrange_layers(None);
    }
}

smithay::delegate_layer_shell!(State);

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::wayland::shell::wlr_layer::Margins;

    #[test]
    fn bars_and_docks() {
        let screen = Size::from((1000, 800));
        let mut free = Rectangle::from_size(screen);
        let bar = LayerSurfaceCachedState {
            size: (0, 30).into(),
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: ExclusiveZone::Exclusive(30),
            ..Default::default()
        };
        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        assert_eq!(place(&bar, screen, free), rect(0, 0, 1000, 30));
        reserve(&bar, &mut free);
        let dock = LayerSurfaceCachedState {
            size: (400, 50).into(),
            anchor: Anchor::BOTTOM,
            exclusive_zone: ExclusiveZone::Exclusive(50),
            margin: Margins {
                bottom: 10,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(place(&dock, screen, free), rect(300, 740, 400, 50));
        reserve(&dock, &mut free);
        assert_eq!(free, rect(0, 30, 1000, 710));
        // A notification goes below the bar, a wallpaper behind it.
        let mut other = LayerSurfaceCachedState {
            size: (200, 100).into(),
            anchor: Anchor::TOP | Anchor::RIGHT,
            ..Default::default()
        };
        assert_eq!(place(&other, screen, free), rect(800, 30, 200, 100));
        other.size = (0, 0).into();
        other.anchor = Anchor::all();
        other.exclusive_zone = ExclusiveZone::DontCare;
        assert_eq!(place(&other, screen, free), rect(0, 0, 1000, 800));
    }
}
