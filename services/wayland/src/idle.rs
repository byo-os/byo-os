//! `ext-idle-notify`: tells apps when nobody has used the computer for a while. The
//! compositor knows, so it is asked with `?idle` and `?active` in turn.

use std::collections::HashMap;

use byo::Prop;
use smithay::input::Seat;
use smithay::reexports::wayland_protocols::ext::idle_notify::v1::server::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1 as Notification},
    ext_idle_notifier_v1::{self, ExtIdleNotifierV1 as Notifier},
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use crate::out::prop;
use crate::state::State;

#[derive(Clone)]
pub struct Wish {
    notification: Notification,
    seat: String,
    /// In milliseconds.
    after: u32,
    /// Whether playing videos don't matter.
    only_input: bool,
}

/// What the compositor hasn't answered yet, by the kind of request and its number.
pub type Wishes = HashMap<(&'static str, u64), Wish>;

pub fn create_globals(display: &DisplayHandle) {
    display.create_global::<State, Notifier, ()>(2, ());
}

impl State {
    fn ask_idle(&mut self, kind: &'static str, wish: Wish) {
        self.idle.retain(|_, w| w.notification.is_alive());
        if !wish.notification.is_alive() {
            return;
        }
        let mut props = Vec::new();
        if kind == "idle" {
            props.push(Prop::val("after", wish.after.to_string()));
        }
        if wish.only_input {
            props.push(Prop::flag("only-input"));
        }
        let seq = self.out.next(kind);
        self.out
            .batch(|em| em.request(kind, seq, &wish.seat, &props));
        self.idle.insert((kind, seq), wish);
    }

    /// `.idle` or `.active`.
    pub fn idle_changed(&mut self, kind: &'static str, seq: u64, props: &[Prop]) {
        let Some(wish) = self.idle.remove(&(kind, seq)) else {
            return;
        };
        if prop(props, "error").is_some() {
            // There is no compositor right now.
            self.later(move |state| state.ask_idle(kind, wish));
            return;
        }
        let next = match kind {
            "idle" => {
                wish.notification.idled();
                "active"
            }
            _ => {
                wish.notification.resumed();
                "idle"
            }
        };
        self.ask_idle(next, wish);
    }
}

impl GlobalDispatch<Notifier, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        notifier: New<Notifier>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(notifier, ());
    }
}

impl Dispatch<Notifier, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Notifier,
        request: ext_idle_notifier_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_idle_notifier_v1::Request;
        let (id, after, seat, only_input) = match request {
            Request::GetIdleNotification { id, timeout, seat } => (id, timeout, seat, false),
            Request::GetInputIdleNotification { id, timeout, seat } => (id, timeout, seat, true),
            _ => return,
        };
        let notification = data_init.init(id, ());
        let seat = Seat::from_resource(&seat);
        let Some(seat) = seat.and_then(|s| state.seat_of(&s).map(|p| p.name.clone())) else {
            return;
        };
        let wish = Wish {
            notification,
            seat,
            after,
            only_input,
        };
        state.ask_idle("idle", wish);
    }
}

impl Dispatch<Notification, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Notification,
        _: ext_idle_notification_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
