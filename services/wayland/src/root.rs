//! Windows and popups: surfaces that aren't part of another one.
//!
//! A window is an `app-window`, whose only child is its `body`. That holds, from back to
//! front, the `tree` with a view for each surface, the `input` view, which takes all events for
//! them, and the popups, which look the same inside.
//!
//! All positions are relative to the body, which is where the client says that its window
//! is without its shadow.

use std::fmt::Write as _;
use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as WindowState;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{
    RegionAttributes, SubsurfaceCachedState, SurfaceAttributes, TraversalAction, with_states,
    with_surface_tree_upward,
};
use smithay::wayland::shell::wlr_layer::LayerSurface;
use smithay::wayland::shell::xdg::{PopupSurface, SurfaceCachedState, ToplevelSurface};
use smithay::xwayland::X11Surface;

use crate::content::{Callbacks, Content};
use crate::layer;
use crate::out::length;

/// What an `input` view wants to know.
const EVENTS: &str =
    "pointerdown, pointermove, pointerup, pointerleave, lostpointercapture, scroll";
const DRAG_EVENTS: &str = "dragover";
const KEY_EVENTS: &str = "focus, blur, keydown, keyup, textinput, composition";

/// How far the view reaches that finds out about clicks outside of a menu.
pub const FAR: f64 = 20_000.0;

#[derive(Debug, Clone)]
pub enum Role {
    Toplevel(ToplevelSurface),
    Popup(PopupSurface),
    /// A panel or something like that.
    Layer(LayerSurface),
    X11(X11Surface),
    /// What an input method suggests.
    Candidates,
}

/// A surface in a window.
pub struct Placed {
    pub surface: WlSurface,
    pub rect: Rectangle<f64, Logical>,
    region: Option<RegionAttributes>,
}

impl Placed {
    fn takes_input_at(&self, at: Point<f64, Logical>) -> bool {
        let is_inside = self.rect.contains(at);
        let is_in = |r: &RegionAttributes| r.contains((at - self.rect.loc).to_i32_floor());
        is_inside && self.region.as_ref().is_none_or(is_in)
    }

    /// The part that takes input, or one that is a bit larger.
    fn input_bounds(&self) -> Option<Rectangle<f64, Logical>> {
        let Some(region) = &self.region else {
            return Some(self.rect);
        };
        let added = region
            .rects
            .iter()
            .filter(|(kind, _)| matches!(kind, smithay::wayland::compositor::RectangleKind::Add));
        let added = added.map(|(_, r)| r.to_f64()).reduce(|a, b| a.merge(b))?;
        let shown = Rectangle::new((0.0, 0.0).into(), self.rect.size);
        let mut part = added.intersection(shown)?;
        part.loc += self.rect.loc;
        Some(part)
    }
}

/// What it looks like without a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Rect,
    /// That of what is drawn.
    Alpha,
}

const MENU_SHADOW: &str = "0 6px 20px rgba(0,0,0,0.5)";
const MENU_LINE: &str = "hairline rgba(0,0,0,0.6)";

pub struct Root {
    pub id: String,
    pub role: Role,
    pub surface: WlSurface,
    pub is_mapped: bool,
    /// The window without its shadow, on its surface.
    pub geometry: Rectangle<i32, Logical>,
    /// From back to front.
    pub surfaces: Vec<Placed>,
    /// Where the body is on the screen, or on that of the parent of a popup.
    pub at: Point<f64, Logical>,
    /// The window that a popup or dialog belongs to.
    pub parent: Option<String>,
    pub title: String,
    /// The name of the app's .desktop file, or something like that.
    pub app: String,
    /// What the window daemon says about it.
    pub mode: String,
    pub is_active: bool,
    pub is_minimized: bool,
    /// Where an X11 app wants it to be.
    pub asked: Option<Point<i32, Logical>>,
    /// Whether we draw the frame.
    pub is_framed: bool,
    /// What gets a shadow, if the app draws none itself.
    shape: Option<Shape>,
    pub radius: f64,
    /// It is a sheet, but not in a theme that has windows for that.
    pub is_framed_dialog: bool,
    /// The mouse cursor over it.
    pub cursor: String,
    pub purpose: &'static str,
    /// An X11 window without a window manager that wants the keyboard, such as a launcher.
    pub is_grabbing: bool,
    /// The seats that have their focus here. It comes back to it if the compositor crashes.
    pub focused_by: String,
    /// Where the caret is, for input methods.
    pub caret: Option<Rectangle<i32, Logical>>,
    /// A menu, which a click elsewhere closes.
    pub is_menu: bool,
    /// Its parent waits for it.
    pub is_modal: bool,
    /// It has tools for its parent.
    pub is_tool: bool,
    /// What others can make dialogs for it with, see `foreign.rs`
    pub handles: Vec<String>,
    /// The app wants the pointer to stay where it is.
    pub is_locked: bool,
    /// The window can have that until it is there: sent as messages then.
    pub wishes: Vec<(&'static str, Vec<Prop>)>,
    /// The one that a panel belongs to
    pub output: Option<Output>,
    pub input: Rectangle<f64, Logical>,
    /// What was sent, to not repeat it.
    frame_sent: Vec<Prop>,
    body_sent: String,
    bus_sent: Vec<Prop>,
    /// Of the program
    pub pid: Option<i32>,
    /// The number of the picture that the window has
    pub icon: Option<u32>,
}

impl Root {
    pub fn new(id: String, role: Role, surface: WlSurface) -> Self {
        Self {
            id,
            role,
            is_mapped: false,
            geometry: Rectangle::default(),
            surfaces: Vec::new(),
            at: Point::default(),
            parent: None,
            title: String::new(),
            app: String::new(),
            mode: String::new(),
            is_active: false,
            is_minimized: false,
            asked: None,
            is_framed: Content::of(&surface, |c| c.is_framed),
            shape: None,
            radius: 0.0,
            is_framed_dialog: false,
            cursor: String::new(),
            purpose: "",
            is_grabbing: false,
            focused_by: String::new(),
            caret: None,
            is_menu: false,
            is_modal: false,
            is_tool: false,
            handles: Vec::new(),
            is_locked: false,
            wishes: Vec::new(),
            output: None,
            input: Rectangle::default(),
            frame_sent: Vec::new(),
            body_sent: String::new(),
            bus_sent: Vec::new(),
            pid: None,
            icon: None,
            surface,
        }
    }

    /// Whether it should come out of its parent, which waits for it
    pub fn is_sheet(&self) -> bool {
        self.is_modal && self.parent.is_some() && self.kind() == "app-window"
    }

    /// Apps leave out their shadow and round corners if there is something next to all edges. A
    /// sheet has its own, and they should know that before they draw it for the first time.
    pub fn update_sheet(&self) {
        let Role::Toplevel(toplevel) = &self.role else {
            return;
        };
        if self.is_sheet() {
            toplevel.with_pending_state(|state| {
                state.states.set(WindowState::TiledLeft);
                state.states.set(WindowState::TiledRight);
                state.states.set(WindowState::TiledTop);
                state.states.set(WindowState::TiledBottom);
            });
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
    }

    pub fn is_popup(&self) -> bool {
        matches!(self.role, Role::Popup(_))
    }

    pub fn is_x11(&self) -> bool {
        matches!(self.role, Role::X11(_))
    }

    /// The type of the object that it is.
    pub fn kind(&self) -> &'static str {
        match &self.role {
            Role::Popup(_) | Role::Layer(_) | Role::Candidates => "view",
            Role::X11(window) if window.is_override_redirect() => "view",
            _ => "app-window",
        }
    }

    fn takes_keys(&self) -> bool {
        match &self.role {
            Role::Layer(_) => layer::takes_keys(&self.surface),
            _ => self.is_grabbing || self.kind() == "app-window",
        }
    }

    /// Whether what had the keyboard before gets it back.
    pub fn is_focus_over(&self) -> bool {
        self.is_grabbing
            || (matches!(self.role, Role::Layer(_)) && layer::wants_focus(&self.surface))
    }

    /// The surface at a point, and where that one begins.
    pub fn hit(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let mut surfaces = self.surfaces.iter().rev();
        let hit = surfaces.find(|s| s.takes_input_at(at))?;
        Some((hit.surface.clone(), hit.rect.loc))
    }

    /// Find out what it consists of now. Returns surfaces that aren't shown any more.
    pub fn update(&mut self, callbacks: &mut Callbacks) -> Vec<WlSurface> {
        let has_buffer = Content::of(&self.surface, |c| c.has_buffer());
        let is_mapped = match &self.role {
            Role::X11(window) => has_buffer && window.is_mapped(),
            Role::Candidates => has_buffer && self.is_active,
            _ => has_buffer,
        };
        self.is_mapped = is_mapped;
        let whole = Content::of(&self.surface, |c| c.size).to_i32_ceil();
        self.geometry = match &self.role {
            Role::X11(_) | Role::Layer(_) | Role::Candidates => Rectangle::from_size(whole),
            Role::Toplevel(_) | Role::Popup(_) => with_states(&self.surface, |states| {
                let mut state = states.cached_state.get::<SurfaceCachedState>();
                state.current().geometry
            })
            .unwrap_or(Rectangle::from_size(whole)),
        };

        let mut surfaces: Vec<Placed> = Vec::new();
        let origin = self.geometry.loc.to_f64().upscale(-1.0);
        with_surface_tree_upward(
            &self.surface,
            origin,
            |_, states, at: &Point<f64, Logical>| {
                if !Content::with(states, |c| c.has_buffer()) {
                    return TraversalAction::SkipChildren;
                }
                TraversalAction::DoChildren(*at + offset(states))
            },
            |surface, states, at| {
                let (shown, size) = Content::with(states, |c| {
                    callbacks.append(&mut c.callbacks);
                    (c.has_buffer(), c.size)
                });
                if shown {
                    let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                    surfaces.push(Placed {
                        surface: surface.clone(),
                        rect: Rectangle::new(*at + offset(states), size),
                        region: attributes.current().input_region.clone(),
                    });
                }
            },
            |_, _, _| true,
        );
        self.shape = self.find_shape(&surfaces);
        let bounds = surfaces.iter().filter_map(Placed::input_bounds);
        self.input = bounds.reduce(|a, b| a.merge(b)).unwrap_or_default();
        let old = std::mem::replace(&mut self.surfaces, surfaces);
        let mut old: Vec<_> = old.into_iter().map(|p| p.surface).collect();
        old.retain(|s| !self.surfaces.iter().any(|p| p.surface == *s));
        old
    }

    /// Apps that draw a shadow say how large they are without it.
    fn find_shape(&self, surfaces: &[Placed]) -> Option<Shape> {
        let main = surfaces.iter().find(|p| p.surface == self.surface)?;
        let geometry = self.geometry.to_f64();
        let is_larger = |a: f64, b: f64| a > b + 1.0;
        if is_larger(main.rect.size.w, geometry.size.w)
            || is_larger(main.rect.size.h, geometry.size.h)
        {
            return None;
        }
        // X11 has alpha only for apps that ask for it, and these are in another window.
        if matches!(self.role, Role::X11(_)) || Content::of(&self.surface, |c| c.is_opaque()) {
            return Some(Shape::Rect);
        }
        let is_opaque = with_states(&self.surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let region = attributes.current().opaque_region.clone()?;
            let (from, to) = (self.geometry.loc, self.geometry.loc + self.geometry.size);
            let xs = [from.x, to.x - 1];
            let mut corners = xs.into_iter().flat_map(|x| [(x, from.y), (x, to.y - 1)]);
            Some(corners.all(|at| region.contains(at)))
        });
        Some(match is_opaque {
            Some(true) => Shape::Rect,
            _ => Shape::Alpha,
        })
    }

    /// Everything about it that has changed.
    pub fn write<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        for placed in &self.surfaces {
            Content::of(&placed.surface, |c| c.write_buffer(em))?;
        }
        let frame = self.frame_props();
        let body = {
            let mut bytes = Vec::new();
            self.write_body(&mut Emitter::new(&mut bytes))?;
            String::from_utf8(bytes).map_err(io::Error::other)?
        };
        let kind = self.kind();
        if self.frame_sent != frame {
            let write = |em: &mut Emitter<W>| {
                em.upsert_with(kind, &self.id, &frame, |em| em.raw(body.as_bytes()))
            };
            // A popup goes into its parent.
            match self.parent.as_ref().filter(|_| self.is_popup()) {
                Some(parent) => em.patch_with("view", &format!("{parent}-body"), &[], write)?,
                None => write(em)?,
            }
        } else if self.body_sent != body {
            em.raw(body.as_bytes())?;
        }
        self.frame_sent = frame;
        self.body_sent = body;
        let mut bus = Content::of(&self.surface, |c| c.bus.clone());
        bus.extend(self.pid.map(|p| Prop::val("pid", p.to_string())));
        if !self.handles.is_empty() {
            bus.push(Prop::val("handles", self.handles.join(" ")));
        }
        if self.parent.is_some() && !bus.is_empty() {
            bus.push(Prop::flag("dialog"));
        }
        if kind == "app-window" && bus != self.bus_sent {
            if bus.is_empty() {
                em.destroy("window-bus", &self.bus_id())?;
            } else {
                let props = [vec![Prop::val("window", self.id.clone())], bus.clone()];
                em.upsert("window-bus", &self.bus_id(), &props.concat())?;
            }
            self.bus_sent = std::mem::take(&mut bus);
        }
        Ok(())
    }

    /// The next time, everything is sent again.
    pub fn forget(&mut self) {
        self.frame_sent.clear();
        self.body_sent.clear();
        self.bus_sent.clear();
        // It only counts for the first time that it is shown.
        Content::of(&self.surface, |c| c.token.clear());
    }

    pub fn bus_id(&self) -> String {
        format!("{}-bus", self.id)
    }

    /// Whether others know where it is on D-Bus.
    pub fn has_bus(&self) -> bool {
        !self.bus_sent.is_empty()
    }

    pub fn was_sent(&self) -> bool {
        !self.frame_sent.is_empty()
    }

    /// What is in it is sent again the next time.
    pub fn forget_body(&mut self) {
        self.body_sent.clear();
    }

    fn frame_props(&self) -> Vec<Prop> {
        let size = self.geometry.size;
        let mut props = Vec::new();
        if self.kind() == "view" {
            props.push(Prop::val("class", "absolute"));
            props.push(length("left", self.at.x));
            props.push(length("top", self.at.y));
            props.push(length("width", size.w as f64));
            props.push(length("height", size.h as f64));
            match &self.role {
                Role::Popup(_) => {
                    let name = match self.shape {
                        Some(Shape::Rect) => "box-shadow",
                        Some(Shape::Alpha) => "drop-shadow",
                        None => return props,
                    };
                    props.push(Prop::val(name, MENU_SHADOW));
                    props.push(Prop::val("outline", MENU_LINE));
                }
                Role::Candidates => props.push(Prop::val("order", "1500000")),
                Role::Layer(_) => {
                    let order = layer::order(layer::layer_of(&self.surface));
                    props.push(Prop::val("order", order));
                }
                _ => props.push(Prop::val("order", "1000000")),
            }
            return props;
        }
        props.push(Prop::val("title", self.title.as_str()));
        if !self.app.is_empty() {
            props.push(Prop::val("app-id", self.app.as_str()));
        }
        let pid = match &self.role {
            // Those say it themselves, as all come from Xwayland.
            Role::X11(window) => window.pid().and_then(|p| i32::try_from(p).ok()),
            _ => self.pid,
        };
        let pid = pid.filter(|p| *p > 1);
        props.extend(pid.map(|p| Prop::val("pid", p.to_string())));
        props.extend(self.icon.map(|i| Prop::val("icon", format!("$img({i})"))));
        props.push(length("width", size.w as f64));
        props.push(length("height", size.h as f64));
        let (min, max) = self.limits();
        for (name, value) in [
            ("min-width", min.w),
            ("min-height", min.h),
            ("max-width", max.w),
            ("max-height", max.h),
        ] {
            if value > 0 {
                props.push(length(name, value as f64));
            }
        }
        if min == max && min.w > 0 && min.h > 0 {
            props.push(Prop::flag("fixed"));
        }
        if let Some(at) = self.asked {
            props.push(length("x", at.x as f64));
            props.push(length("y", at.y as f64));
        }
        if let Some(parent) = &self.parent {
            props.push(Prop::val("parent", parent.as_str()));
        }
        let token = match &self.role {
            Role::X11(window) => window.startup_id().unwrap_or_default(),
            _ => Content::of(&self.surface, |c| c.token.clone()),
        };
        if byo_kit::opening::is_token(&token) {
            props.push(Prop::val("token", token));
        }
        if self.is_modal {
            props.push(Prop::flag("modal"));
        }
        if self.is_sheet() {
            props.push(Prop::flag("sheet"));
        }
        if self.is_tool && self.parent.is_some() {
            props.push(Prop::flag("tool"));
        }
        // The client draws each size itself.
        props.push(Prop::flag("picture"));
        if !self.is_framed {
            props.push(Prop::val("decorations", "none"));
            let start = self.geometry.loc;
            let controls = Content::of(&self.surface, |c| {
                c.controls.as_ref().map(|c| c.props(start))
            });
            props.extend(controls.into_iter().flatten());
            match self.shape {
                Some(Shape::Rect) => props.push(Prop::val("shape", "rect")),
                Some(Shape::Alpha) => props.push(Prop::val("shape", "alpha")),
                None => {}
            }
        }
        props
    }

    fn limits(&self) -> (Size<i32, Logical>, Size<i32, Logical>) {
        match &self.role {
            Role::X11(window) => (
                window.min_size().unwrap_or_default(),
                window.max_size().unwrap_or_default(),
            ),
            _ => with_states(&self.surface, |states| {
                let mut state = states.cached_state.get::<SurfaceCachedState>();
                (state.current().min_size, state.current().max_size)
            }),
        }
    }

    fn write_body<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.id);
        let fill = [Prop::val("class", "absolute left-0 top-0 w-full h-full")];
        em.upsert_with("view", &part("body"), &fill, |em| {
            if self.is_menu {
                let far = [
                    Prop::val("class", "absolute"),
                    length("left", -FAR),
                    length("top", -FAR),
                    length("width", 2.0 * FAR),
                    length("height", 2.0 * FAR),
                    Prop::val("events", EVENTS),
                ];
                em.upsert("view", &part("outside"), &far)?;
            }
            // Some apps draw a shadow around it in any case.
            let class = match self.is_sheet() && !self.is_framed_dialog {
                true => format!(
                    "absolute w-full h-full overflow-clip rounded-b-[{}px] pointer-events-none",
                    self.radius
                ),
                false => "absolute pointer-events-none".to_owned(),
            };
            let tree = [Prop::val("class", class)];
            em.upsert_with("view", &part("tree"), &tree, |em| {
                self.surfaces
                    .iter()
                    .try_for_each(|p| self.write_surface(em, p))
            })?;
            let mut input = vec![
                Prop::val("class", "absolute"),
                length("left", self.input.loc.x),
                length("top", self.input.loc.y),
                length("width", self.input.size.w),
                length("height", self.input.size.h),
            ];
            if self.takes_keys() {
                input.push(Prop::val(
                    "events",
                    format!("{EVENTS}, {DRAG_EVENTS}, {KEY_EVENTS}"),
                ));
                input.push(Prop::flag("focusable"));
                if self.is_focus_over() {
                    input.push(Prop::flag("focus-over"));
                }
                if !self.focused_by.is_empty() {
                    input.push(Prop::val("autofocus", self.focused_by.as_str()));
                }
                if self.is_locked {
                    input.push(Prop::flag("pointer-lock"));
                }
                if !self.purpose.is_empty() {
                    input.push(Prop::val("input-purpose", self.purpose));
                }
            } else {
                input.push(Prop::val("events", format!("{EVENTS}, {DRAG_EVENTS}")));
            }
            if !self.cursor.is_empty() {
                input.push(Prop::val("cursor", self.cursor.as_str()));
            }
            em.upsert("view", &part("input"), &input)?;
            let Some(caret) = self.caret else {
                return Ok(());
            };
            let caret = [
                Prop::val("class", "absolute pointer-events-none"),
                length("left", caret.loc.x as f64),
                length("top", caret.loc.y as f64),
                length("width", caret.size.w.max(1) as f64),
                length("height", caret.size.h.max(1) as f64),
            ];
            em.upsert("view", &part("caret"), &caret)
        })
    }

    fn write_surface<W: Write>(&self, em: &mut Emitter<W>, placed: &Placed) -> io::Result<()> {
        let mut class = String::from("absolute pointer-events-none");
        Content::of(&placed.surface, |c| {
            // The frame has round corners.
            if self.radius > 0.0 && placed.surface == self.surface {
                let _ = write!(class, " rounded-{}-[{}px]", c.bottom(), self.radius);
            }
            let mut props = vec![Prop::val("class", class)];
            props.extend(c.placed(placed.rect));
            props.extend(c.picture());
            if c.keeps_awake > 0 {
                props.push(Prop::flag("keep-awake"));
            }
            em.upsert("view", &c.view_id(), &props)
        })
    }
}

fn offset(states: &smithay::wayland::compositor::SurfaceData) -> Point<f64, Logical> {
    if states.role != Some("subsurface") {
        return Point::default();
    }
    let mut state = states.cached_state.get::<SubsurfaceCachedState>();
    state.current().location.to_f64()
}
