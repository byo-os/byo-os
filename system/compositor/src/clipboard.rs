//! The clipboard of the system that our window is in, such as macOS, and ours are the same.
//!
//! A thread does all of it, so nobody waits if another program takes long to say what it has copied. It gets
//! what the orchestrator says about clipboards (see [`Feed`]), and answers by itself. See “Outside” in
//! `CLIPBOARD.md`.

mod exchange;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(target_os = "macos", test))]
mod uti;
#[cfg(target_os = "linux")]
mod x11;

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper};

use crate::events::seat::client_name;
use crate::io::StdoutEmitter;
use crate::screens::has_focus;
use exchange::{Exchange, Host, Input};

/// Only for a window. There is no other system around it if it is all that there is.
pub struct ClipboardPlugin;

impl Plugin for ClipboardPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = channel();
        app.insert_resource(Outside {
            feed: Feed(sender),
            inputs: Mutex::new(Some(receiver)),
        })
        .add_systems(Update, watch_window);
    }
}

#[derive(Resource)]
pub struct Outside {
    pub feed: Feed,
    /// For the thread, until it has started
    inputs: Mutex<Option<Receiver<Input>>>,
}

/// Where the thread gets to know what happens
#[derive(Clone)]
pub struct Feed(Sender<Input>);

impl Feed {
    /// Pass on what is about clipboards. Without the thread, nobody wants to know.
    pub fn tell(&self, commands: &[byo::Command]) {
        for command in commands.iter().filter(|c| exchange::concerns(c)) {
            let _ = self.0.send(Input::Command(command.clone()));
        }
    }
}

/// Starts once there is a window, and says when it gets the focus, as someone may have copied something elsewhere
/// before.
fn watch_window(
    outside: Res<Outside>,
    emitter: Res<StdoutEmitter>,
    windows: Query<(&Window, &RawHandleWrapper), With<PrimaryWindow>>,
    all: Query<&Window>,
    mut was_focused: Local<Option<bool>>,
) {
    let Ok((_, handle)) = windows.single() else {
        return;
    };
    let is_focused = has_focus(&all);
    if *was_focused == Some(is_focused) {
        return;
    }
    if was_focused.is_none()
        && let Some(inputs) = outside.inputs.lock().unwrap().take()
    {
        start(handle, inputs, emitter.clone());
    }
    *was_focused = Some(is_focused);
    let _ = outside.feed.0.send(Input::Focus(is_focused));
}

fn start(_handle: &RawHandleWrapper, inputs: Receiver<Input>, emitter: StdoutEmitter) {
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::RawDisplayHandle;
        let is_x11 = matches!(
            _handle.get_display_handle(),
            RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)
        );
        if !is_x11 {
            info!("the clipboard isn't shared with other Wayland apps");
            return;
        }
    }
    let thread = std::thread::Builder::new().name("byo-clipboard".into());
    let result = thread.spawn(move || {
        #[cfg(target_os = "macos")]
        run(mac::Pasteboard::new(), inputs, emitter);
        #[cfg(target_os = "linux")]
        match x11::Selection::new() {
            Ok(host) => run(host, inputs, emitter),
            Err(e) => warn!("the clipboard isn't shared: {e}"),
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        drop((inputs, emitter));
    });
    if let Err(e) = result {
        warn!("the clipboard isn't shared: {e}");
    }
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn run(host: impl Host, inputs: Receiver<Input>, emitter: StdoutEmitter) {
    let mut exchange = Exchange::new(host, emitter, client_name(), Instant::now());
    exchange.start();
    loop {
        match inputs.recv_timeout(exchange.wait()) {
            Ok(input) => exchange.input(input, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        exchange.tick(Instant::now());
    }
}
