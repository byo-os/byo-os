//! `color-representation-v1`: how colors of a video become red, green and blue.

use smithay::reexports::wayland_protocols::wp::color_representation::v1::server::{
    wp_color_representation_manager_v1::{self, WpColorRepresentationManagerV1},
    wp_color_representation_surface_v1::{
        self, AlphaMode, Coefficients, Error, Range, WpColorRepresentationSurfaceV1,
    },
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum, Weak,
};
use smithay::wayland::compositor::{Cacheable, with_states};

use byo::Prop;

use crate::state::State;

/// The matrix and range of a surface. The compositor guesses what is unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Colors {
    matrix: Option<&'static str>,
    range: Option<&'static str>,
}

impl Cacheable for Colors {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

impl Colors {
    pub fn props(&self) -> impl Iterator<Item = Prop> {
        let matrix = self.matrix.map(|m| Prop::val("color-matrix", m));
        let range = self.range.map(|r| Prop::val("color-range", r));
        matrix.into_iter().chain(range)
    }
}

const MATRICES: [(Coefficients, &str); 3] = [
    (Coefficients::Bt601, "bt601"),
    (Coefficients::Bt709, "bt709"),
    (Coefficients::Bt2020, "bt2020"),
];

const RANGES: [(Range, &str); 2] = [(Range::Limited, "limited"), (Range::Full, "full")];

fn find<T: Copy + PartialEq>(names: &[(T, &'static str)], value: WEnum<T>) -> Option<&'static str> {
    let value = value.into_result().ok()?;
    names.iter().find(|(v, _)| *v == value).map(|(_, n)| *n)
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, WpColorRepresentationManagerV1, ()>(1, ());
}

impl GlobalDispatch<WpColorRepresentationManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WpColorRepresentationManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(manager, ());
        manager.supported_alpha_mode(AlphaMode::PremultipliedElectrical);
        for (matrix, _) in MATRICES {
            for (range, _) in RANGES {
                manager.supported_coefficients_and_ranges(matrix, range);
            }
        }
        manager.done();
    }
}

/// Set on a surface that has the extension.
struct HasColors(std::sync::atomic::AtomicBool);

fn set_has_colors(surface: &WlSurface, value: bool) -> bool {
    with_states(surface, |states| {
        let has = states
            .data_map
            .get_or_insert_threadsafe(|| HasColors(false.into()));
        has.0.swap(value, std::sync::atomic::Ordering::Relaxed)
    })
}

impl Dispatch<WpColorRepresentationManagerV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        manager: &WpColorRepresentationManagerV1,
        request: wp_color_representation_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_color_representation_manager_v1::Request::GetSurface { id, surface } = request {
            data_init.init(id, surface.downgrade());
            if set_has_colors(&surface, true) {
                manager.post_error(
                    wp_color_representation_manager_v1::Error::SurfaceExists,
                    "the surface has one already",
                );
            }
        }
    }
}

impl Dispatch<WpColorRepresentationSurfaceV1, Weak<WlSurface>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WpColorRepresentationSurfaceV1,
        request: wp_color_representation_surface_v1::Request,
        surface: &Weak<WlSurface>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Ok(surface) = surface.upgrade() else {
            if !matches!(
                request,
                wp_color_representation_surface_v1::Request::Destroy
            ) {
                resource.post_error(Error::Inert, "the surface is gone");
            }
            return;
        };
        let set = |colors: Colors| {
            with_states(&surface, |states| {
                *states.cached_state.get::<Colors>().pending() = colors;
            });
        };
        match request {
            wp_color_representation_surface_v1::Request::SetCoefficientsAndRange {
                coefficients,
                range,
            } => {
                let matrix = find(&MATRICES, coefficients);
                let range = find(&RANGES, range);
                if matrix.is_none() || range.is_none() {
                    resource.post_error(Error::Coefficients, "not supported");
                    return;
                }
                set(Colors { matrix, range });
            }
            wp_color_representation_surface_v1::Request::SetAlphaMode { alpha_mode } => {
                if alpha_mode != WEnum::Value(AlphaMode::PremultipliedElectrical) {
                    resource.post_error(Error::AlphaMode, "not supported");
                }
            }
            wp_color_representation_surface_v1::Request::Destroy => {
                set(Colors::default());
                set_has_colors(&surface, false);
            }
            _ => {}
        }
    }
}
