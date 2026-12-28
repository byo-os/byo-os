//! `xdg-activation`: which window belongs to what someone has opened.
//!
//! Smithay does this for tokens that apps make for each other. It doesn't pass on those that it hasn't made, though, such
//! as ours, which programs get from `byo-apps` when they start. See “Where windows come from” in `WINDOWS.md`.

use byo::Prop;
use byo_kit::opening::is_token;
use smithay::reexports::wayland_protocols::xdg::activation::v1::server::{
    xdg_activation_token_v1::XdgActivationTokenV1,
    xdg_activation_v1::{Request, XdgActivationV1},
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, delegate_dispatch, delegate_global_dispatch,
};
use smithay::wayland::xdg_activation::{ActivationTokenData, XdgActivationState};

use crate::content::Content;
use crate::state::State;

impl State {
    /// An app says that this window is for one of our tokens, which may be before it is a window.
    fn use_token(&mut self, surface: &WlSurface, token: String) {
        let is_mapped = self.root_of(surface).is_some_and(|r| r.is_mapped);
        if !is_mapped {
            return Content::of(surface, |c| c.token = token);
        }
        // It could have made that up, which the window daemon knows.
        let props = [Prop::val("token", token), Prop::flag("needs-token")];
        self.ask(surface, "activate", &props);
    }
}

impl Dispatch<XdgActivationV1, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        activation: &XdgActivationV1,
        request: Request,
        data: &(),
        display: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            Request::Activate { token, surface } if is_token(&token) => {
                state.use_token(&surface, token);
            }
            request => {
                <XdgActivationState as Dispatch<XdgActivationV1, (), Self>>::request(
                    state, client, activation, request, data, display, init,
                );
            }
        }
    }
}

delegate_dispatch!(State: [XdgActivationTokenV1: ActivationTokenData] => XdgActivationState);
delegate_global_dispatch!(State: [XdgActivationV1: ()] => XdgActivationState);
