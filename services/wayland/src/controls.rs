//! Where the buttons of a window go in a title bar that the app draws. A plugin of ours in apps
//! with GTK says it (`services/toolkits/gtk`), and the window daemon puts its own there.

use byo::Prop;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New,
};
use smithay::utils::{Logical, Point, Rectangle};

use crate::content::Content;
use crate::state::State;

/// Of `byo-window-controls-v1.xml`
#[allow(
    dead_code,
    non_camel_case_types,
    unused_unsafe,
    unused_variables,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    missing_docs,
    clippy::all
)]
mod protocol {
    use smithay::reexports::wayland_server;
    use wayland_server::protocol::*;

    pub mod interfaces {
        use smithay::reexports::wayland_server;
        use wayland_server::backend as wayland_backend;
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/byo-window-controls-v1.xml");
    }
    use interfaces::*;
    wayland_scanner::generate_server_code!("protocols/byo-window-controls-v1.xml");
}

use protocol::byo_window_controls_v1::{self, ByoWindowControlsV1};

/// A place for buttons
#[derive(Debug, Clone, PartialEq)]
pub struct Controls {
    /// In the surface
    place: Rectangle<i32, Logical>,
    buttons: Vec<&'static str>,
}

impl Controls {
    fn new(place: Rectangle<i32, Logical>, buttons: &str) -> Option<Self> {
        let known = ["close", "minimize", "maximize"];
        let is_named = |known: &&str| buttons.split(',').any(|b| b.trim() == *known);
        let buttons: Vec<_> = known.into_iter().filter(is_named).collect();
        (!place.is_empty() && !buttons.is_empty()).then_some(Self { place, buttons })
    }

    /// As props of the window, which begins at a point of the surface
    pub fn props(&self, start: Point<i32, Logical>) -> [Prop; 2] {
        let (at, size) = (self.place.loc - start, self.place.size);
        let place = format!("{} {} {} {}", at.x, at.y, size.w, size.h);
        [
            Prop::val("controls", place),
            Prop::val("buttons", self.buttons.join(",")),
        ]
    }
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, ByoWindowControlsV1, ()>(1, ());
}

impl GlobalDispatch<ByoWindowControlsV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        new: New<ByoWindowControlsV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(new, ());
    }
}

impl Dispatch<ByoWindowControlsV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ByoWindowControlsV1,
        request: byo_window_controls_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let byo_window_controls_v1::Request::Set {
            surface,
            x,
            y,
            width,
            height,
            buttons,
        } = request
        else {
            return;
        };
        let place = Rectangle::new((x, y).into(), (width.max(0), height.max(0)).into());
        let new = Controls::new(place, &buttons);
        let old = Content::of(&surface, |c| {
            std::mem::replace(&mut c.controls, new.clone())
        });
        if old != new
            && let Some(root) = state.root_of(&surface).filter(|r| r.is_mapped)
        {
            let id = root.id.clone();
            state.refresh(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        let place = Rectangle::new((30, 28).into(), (84, 24).into());
        let controls = Controls::new(place, "maximize, close,pin").unwrap();
        let [place_prop, buttons] = controls.props((24, 20).into());
        assert_eq!(place_prop, Prop::val("controls", "6 8 84 24"));
        assert_eq!(buttons, Prop::val("buttons", "close,maximize"));
        assert_eq!(Controls::new(place, ""), None);
        assert_eq!(Controls::new(Rectangle::default(), "close"), None);
    }
}
