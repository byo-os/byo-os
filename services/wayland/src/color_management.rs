//! `color-management-v1`: what the numbers in the pictures of a surface stand for, which can be HDR. See `COLOR.md` of the
//! compositor.
//!
//! Apps only hear of it once a screen shows HDR. Otherwise, some would send something that has to be converted to sRGB, which
//! they do better themselves.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use smithay::reexports::wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_output_v1::{self, WpColorManagementOutputV1},
    wp_color_management_surface_feedback_v1::{self, WpColorManagementSurfaceFeedbackV1},
    wp_color_management_surface_v1::{self, WpColorManagementSurfaceV1},
    wp_color_manager_v1::{
        self, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
    },
    wp_image_description_creator_icc_v1::{self, WpImageDescriptionCreatorIccV1},
    wp_image_description_creator_params_v1::{self, WpImageDescriptionCreatorParamsV1},
    wp_image_description_info_v1::{self, WpImageDescriptionInfoV1},
    wp_image_description_v1::{self, Cause, WpImageDescriptionV1},
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum, Weak,
};
use smithay::wayland::compositor::{Cacheable, with_states};

use byo::Prop;

use crate::state::State;

/// White in HDR, in cd/m²
const WHITE: f64 = 203.0;

/// What a surface says about its pictures. Without a color, it is sRGB.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Light {
    color: Option<&'static str>,
    /// How bright white and the brightest thing are, in cd/m²
    white: Option<f64>,
    most: Option<u32>,
}

impl Cacheable for Light {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

impl Light {
    pub fn props(&self) -> impl Iterator<Item = Prop> {
        let color = self.color.map(|c| Prop::val("color", c));
        let white = self.white.filter(|_| self.color.is_some());
        let white = white.map(|w| Prop::val("white-luminance", w.to_string()));
        let most = self.most.filter(|_| self.color.is_some());
        let most = most.map(|m| Prop::val("max-luminance", m.to_string()));
        color.into_iter().chain(white).chain(most)
    }

    /// What numbers with 1 for 80 cd/m² are, as on Windows
    const WINDOWS: Self = Self {
        color: Some("scrgb-linear"),
        white: Some(WHITE),
        most: None,
    };
}

/// What an app says about its pictures, piece by piece
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Params {
    curve: Option<TransferFunction>,
    primaries: Option<Primaries>,
    /// What 1 is, or the most in HDR, and what white is, in cd/m²
    luminances: Option<(u32, u32)>,
    mastering: Option<u32>,
    most: Option<u32>,
}

impl Params {
    /// `None` if we don't know this combination
    fn light(&self) -> Option<Light> {
        let color = match (self.primaries?, self.curve?) {
            (Primaries::Srgb, TransferFunction::Srgb | TransferFunction::Gamma22) => {
                return Some(Light::default());
            }
            (Primaries::DisplayP3, TransferFunction::Srgb | TransferFunction::Gamma22) => {
                "display-p3"
            }
            (Primaries::Bt2020, TransferFunction::St2084Pq) => "bt2020-pq",
            (Primaries::Bt2020, TransferFunction::Hlg) => "bt2020-hlg",
            (Primaries::Srgb, TransferFunction::ExtLinear) => "scrgb-linear",
            _ => return None,
        };
        let white = self.luminances.map(|(one, white)| {
            let (one, white) = (f64::from(one), f64::from(white));
            // The compositor takes 1 for 80 cd/m² there.
            let is_linear = color == "scrgb-linear";
            if is_linear { white * 80.0 / one } else { white }
        });
        Some(Light {
            color: Some(color),
            white: white.filter(|_| color != "display-p3"),
            most: self
                .most
                .or(self.mastering)
                .filter(|_| color != "display-p3"),
        })
    }
}

/// What the main screen shows, for apps that ask how to draw
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    /// `None` without HDR
    pub headroom: Option<f64>,
    pub has_only_p3: bool,
}

impl Shown {
    const SDR: Self = Self {
        headroom: None,
        has_only_p3: false,
    };

    /// The same number is the same description.
    fn identity(&self) -> u32 {
        let steps = self
            .headroom
            .map_or(0, |h| (h * 4.0).clamp(0.0, 1000.0) as u32 + 1);
        1 + steps * 2 + u32::from(self.has_only_p3)
    }

    fn light(&self) -> Light {
        Light {
            color: self.headroom.map(|_| "bt2020-pq"),
            white: None,
            most: None,
        }
    }
}

/// Those of apps have others than ours.
fn next_identity() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(10_000);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What is behind a `wp_image_description_v1`
pub struct Description {
    /// `None` if it isn't supported
    light: Option<Light>,
    /// If it is one of ours, all is known about it.
    shown: Option<Shown>,
}

/// Those who want to know if something changes
#[derive(Default)]
pub struct ColorManagement {
    has_global: bool,
    shown: Option<Shown>,
    outputs: Vec<WpColorManagementOutputV1>,
    surfaces: Vec<WpColorManagementSurfaceFeedbackV1>,
}

impl ColorManagement {
    fn shown(&self) -> Shown {
        self.shown.unwrap_or(Shown::SDR)
    }

    /// The main screen may show something else now. `None` if it has no HDR.
    pub fn follow(&mut self, display: &DisplayHandle, shown: Option<Shown>) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if !std::mem::replace(&mut self.has_global, true) {
            display.create_global::<State, WpColorManagerV1, ()>(1, ());
        }
        self.outputs.retain(Resource::is_alive);
        self.surfaces.retain(Resource::is_alive);
        for output in &self.outputs {
            output.image_description_changed();
        }
        let identity = self.shown().identity();
        for surface in &self.surfaces {
            surface.preferred_changed(identity);
        }
    }
}

impl GlobalDispatch<WpColorManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WpColorManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(manager, ());
        manager.supported_intent(RenderIntent::Perceptual);
        for feature in [
            Feature::Parametric,
            Feature::SetLuminances,
            Feature::SetMasteringDisplayPrimaries,
            Feature::WindowsScrgb,
        ] {
            manager.supported_feature(feature);
        }
        for curve in [
            TransferFunction::Srgb,
            TransferFunction::Gamma22,
            TransferFunction::ExtLinear,
            TransferFunction::St2084Pq,
            TransferFunction::Hlg,
        ] {
            manager.supported_tf_named(curve);
        }
        for primaries in [Primaries::Srgb, Primaries::DisplayP3, Primaries::Bt2020] {
            manager.supported_primaries_named(primaries);
        }
        manager.done();
    }
}

/// Set on a surface that has the extension.
struct HasLight(AtomicBool);

fn set_has_light(surface: &WlSurface, value: bool) -> bool {
    with_states(surface, |states| {
        let has = states
            .data_map
            .get_or_insert_threadsafe(|| HasLight(false.into()));
        has.0.swap(value, Ordering::Relaxed)
    })
}

fn describe(
    data_init: &mut DataInit<'_, State>,
    new: New<WpImageDescriptionV1>,
    light: Option<Light>,
    shown: Option<Shown>,
) {
    let description = data_init.init(new, Description { light, shown });
    match (light, shown) {
        (None, _) => {
            let text = "this combination isn't supported";
            description.failed(Cause::Unsupported, text.to_owned());
        }
        (_, Some(shown)) => description.ready(shown.identity()),
        _ => description.ready(next_identity()),
    }
}

impl Dispatch<WpColorManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        manager: &WpColorManagerV1,
        request: wp_color_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_color_manager_v1::{Error, Request};
        match request {
            Request::GetOutput { id, .. } => {
                let output = data_init.init(id, ());
                state.colors.outputs.push(output);
            }
            Request::GetSurface { id, surface } => {
                data_init.init(id, surface.downgrade());
                if set_has_light(&surface, true) {
                    manager.post_error(Error::SurfaceExists, "the surface has one already");
                }
            }
            Request::GetSurfaceFeedback { id, surface } => {
                let feedback = data_init.init(id, surface.downgrade());
                state.colors.surfaces.push(feedback);
            }
            Request::CreateIccCreator { obj } => {
                data_init.init(obj, ());
                manager.post_error(Error::UnsupportedFeature, "no ICC profiles");
            }
            Request::CreateParametricCreator { obj } => {
                data_init.init(obj, Mutex::new(Params::default()));
            }
            Request::CreateWindowsScrgb { image_description } => {
                describe(data_init, image_description, Some(Light::WINDOWS), None);
            }
            _ => {}
        }
    }
}

impl Dispatch<WpColorManagementOutputV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpColorManagementOutputV1,
        request: wp_color_management_output_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_color_management_output_v1::Request;
        if let Request::GetImageDescription { image_description } = request {
            let shown = state.colors.shown();
            describe(
                data_init,
                image_description,
                Some(shown.light()),
                Some(shown),
            );
        }
    }
}

impl Dispatch<WpColorManagementSurfaceV1, Weak<WlSurface>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WpColorManagementSurfaceV1,
        request: wp_color_management_surface_v1::Request,
        surface: &Weak<WlSurface>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use wp_color_management_surface_v1::{Error, Request};
        let Ok(surface) = surface.upgrade() else {
            if !matches!(request, Request::Destroy) {
                resource.post_error(Error::Inert, "the surface is gone");
            }
            return;
        };
        let set = |light: Light| {
            with_states(&surface, |states| {
                *states.cached_state.get::<Light>().pending() = light;
            });
        };
        match request {
            Request::SetImageDescription {
                image_description,
                render_intent,
            } => {
                if render_intent != WEnum::Value(RenderIntent::Perceptual) {
                    resource.post_error(Error::RenderIntent, "not supported");
                    return;
                }
                let description = image_description.data::<Description>();
                match description.and_then(|d| d.light) {
                    Some(light) => set(light),
                    None => resource.post_error(Error::ImageDescription, "it isn't ready"),
                }
            }
            Request::UnsetImageDescription => set(Light::default()),
            Request::Destroy => {
                set(Light::default());
                set_has_light(&surface, false);
            }
            _ => {}
        }
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, Weak<WlSurface>> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WpColorManagementSurfaceFeedbackV1,
        request: wp_color_management_surface_feedback_v1::Request,
        surface: &Weak<WlSurface>,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_color_management_surface_feedback_v1::{Error, Request};
        let new = match request {
            Request::GetPreferred { image_description }
            | Request::GetPreferredParametric { image_description } => image_description,
            _ => return,
        };
        let shown = state.colors.shown();
        describe(data_init, new, Some(shown.light()), Some(shown));
        if surface.upgrade().is_err() {
            resource.post_error(Error::Inert, "the surface is gone");
        }
    }
}

/// It can't be asked for without an error.
impl Dispatch<WpImageDescriptionCreatorIccV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpImageDescriptionCreatorIccV1,
        request: wp_image_description_creator_icc_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_image_description_creator_icc_v1::Request;
        if let Request::Create { image_description } = request {
            describe(data_init, image_description, None, None);
        }
    }
}

impl Dispatch<WpImageDescriptionCreatorParamsV1, Mutex<Params>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WpImageDescriptionCreatorParamsV1,
        request: wp_image_description_creator_params_v1::Request,
        params: &Mutex<Params>,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_image_description_creator_params_v1::{Error, Request};
        let mut params = params.lock().unwrap_or_else(PoisonError::into_inner);
        let is_again = match request {
            Request::Create { image_description } => {
                let is_complete = params.curve.is_some() && params.primaries.is_some();
                describe(data_init, image_description, params.light(), None);
                if !is_complete {
                    resource.post_error(Error::IncompleteSet, "no curve or no primaries");
                }
                return;
            }
            Request::SetTfNamed { tf } => {
                let Ok(tf) = tf.into_result() else {
                    resource.post_error(Error::InvalidTf, "unknown");
                    return;
                };
                params.curve.replace(tf).is_some()
            }
            Request::SetPrimariesNamed { primaries } => {
                let Ok(primaries) = primaries.into_result() else {
                    resource.post_error(Error::InvalidPrimariesNamed, "unknown");
                    return;
                };
                params.primaries.replace(primaries).is_some()
            }
            Request::SetLuminances {
                min_lum,
                max_lum,
                reference_lum,
            } => {
                // The least is in ten-thousandths.
                let least = min_lum / 10_000;
                if max_lum <= least || reference_lum <= least {
                    resource.post_error(Error::InvalidLuminance, "less than the least");
                    return;
                }
                let new = (max_lum, reference_lum);
                params.luminances.replace(new).is_some()
            }
            Request::SetMasteringLuminance { max_lum, .. } => {
                params.mastering.replace(max_lum).is_some()
            }
            Request::SetMaxCll { max_cll } => params.most.replace(max_cll).is_some(),
            // They don't change how we show it.
            Request::SetMasteringDisplayPrimaries { .. } | Request::SetMaxFall { .. } => false,
            Request::SetTfPower { .. } | Request::SetPrimaries { .. } => {
                resource.post_error(Error::UnsupportedFeature, "only those with names");
                return;
            }
            _ => false,
        };
        if is_again {
            resource.post_error(Error::AlreadySet, "it was set before");
        }
    }
}

impl Dispatch<WpImageDescriptionV1, Description> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        description: &Description,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use wp_image_description_v1::{Error, Request};
        let Request::GetInformation { information } = request else {
            return;
        };
        let info = data_init.init(information, ());
        match (description.shown, description.light) {
            (Some(shown), _) => tell(&info, shown),
            (None, Some(_)) => resource.post_error(Error::NoInformation, "it is your own"),
            (None, None) => resource.post_error(Error::NotReady, "it has failed"),
        }
    }
}

/// Only events
impl Dispatch<WpImageDescriptionInfoV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpImageDescriptionInfoV1,
        _: wp_image_description_info_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

/// Red, green, blue and white, in millionths
const SRGB: [i32; 8] = [
    640_000, 330_000, 300_000, 600_000, 150_000, 60_000, 312_700, 329_000,
];
const P3: [i32; 8] = [
    680_000, 320_000, 265_000, 690_000, 150_000, 60_000, 312_700, 329_000,
];
const BT2020: [i32; 8] = [
    708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000,
];

fn tell(info: &WpImageDescriptionInfoV1, shown: Shown) {
    let (name, primaries, curve) = match shown.headroom {
        Some(_) => (Primaries::Bt2020, BT2020, TransferFunction::St2084Pq),
        None => (Primaries::Srgb, SRGB, TransferFunction::Srgb),
    };
    let [a, b, c, d, e, f, g, h] = primaries;
    info.primaries(a, b, c, d, e, f, g, h);
    info.primaries_named(name);
    info.tf_named(curve);
    // The least is in ten-thousandths.
    let (least, most, white) = match shown.headroom {
        Some(_) => (50, 10_000, WHITE as u32),
        None => (2000, 80, 80),
    };
    info.luminances(least, most, white);
    let target = match shown {
        Shown { headroom: None, .. } => SRGB,
        Shown { has_only_p3, .. } => {
            if has_only_p3 {
                P3
            } else {
                BT2020
            }
        }
    };
    let [a, b, c, d, e, f, g, h] = target;
    info.target_primaries(a, b, c, d, e, f, g, h);
    let most = shown.headroom.map_or(80, |h| (h * WHITE) as u32);
    info.target_luminance(least, most);
    info.done();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(params: Params) -> Option<String> {
        let light = params.light()?;
        let props = light.props().map(|p| match p {
            Prop::Value { key, value } => format!("{key}={value}"),
            _ => String::new(),
        });
        Some(props.collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn what_pictures_say() {
        let of = |primaries, curve| Params {
            primaries: Some(primaries),
            curve: Some(curve),
            ..Params::default()
        };
        let srgb = of(Primaries::Srgb, TransferFunction::Gamma22);
        assert_eq!(props(srgb).as_deref(), Some(""));
        let film = Params {
            luminances: Some((10_000, 100)),
            mastering: Some(4000),
            ..of(Primaries::Bt2020, TransferFunction::St2084Pq)
        };
        let known = "color=bt2020-pq white-luminance=100 max-luminance=4000";
        assert_eq!(props(film).as_deref(), Some(known));
        // 1 is white there.
        let light = Params {
            luminances: Some((203, 203)),
            ..of(Primaries::Srgb, TransferFunction::ExtLinear)
        };
        let known = "color=scrgb-linear white-luminance=80";
        assert_eq!(props(light).as_deref(), Some(known));
        assert_eq!(props(of(Primaries::Srgb, TransferFunction::Hlg)), None);
        assert_eq!(props(Params::default()), None);
    }

    #[test]
    fn descriptions_have_numbers() {
        let shown = |headroom, has_only_p3| Shown {
            headroom,
            has_only_p3,
        };
        let all = [
            Shown::SDR,
            shown(Some(1.0), false),
            shown(Some(1.25), false),
            shown(Some(1.25), true),
        ];
        let mut numbers = all.map(|s| s.identity()).to_vec();
        numbers.dedup();
        assert_eq!(numbers.len(), all.len());
        assert!(next_identity() > shown(Some(1e9), true).identity());
    }
}
