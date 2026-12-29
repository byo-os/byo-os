//! Connections to linked devices. They take place in threads, and the window hears what came of them.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use byo_peers::{Class, Error};
use byo_remote::peers::Peers;
use byo_remote::screens::{CONTROL, SCREEN};
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::ToHost;
use serde_json::json;

use crate::ours::{News, Ours, Tell};
use crate::ssh::Why;

/// How long to look for a device each time
const REACHING: Duration = Duration::from_secs(20);

/// Look at the screen of a device. `token` is what [`control`] says as well.
pub fn look(peers: Peers, device: String, token: String, start: ToHost, tell: Tell) {
    thread::spawn(move || {
        let asking = tell.clone();
        let confirming = || tell(News::Confirming);
        let opened = peers
            .pass(&device, SCREEN, SCREEN, confirming)
            .and_then(|pass| {
                pass.class(Class::Live)
                    .args(json!({ "token": token }))
                    .wait(REACHING)
                    .open_asking(|| asking(News::Asking))
            });
        match opened {
            Ok(stream) => Ours::over(stream.into_socket(), start, tell),
            Err(e) => tell(News::Gone(Why::Linked(e))),
        }
    });
}

/// Also do something there.
pub fn control(peers: Peers, device: String, token: String, tell: Tell) {
    thread::spawn(move || {
        let opened = peers
            .pass(&device, CONTROL, SCREEN, || ())
            .and_then(|pass| {
                pass.class(Class::Input)
                    .args(json!({ "token": token }))
                    .wait(REACHING)
                    .open()
            });
        let link = opened.map(|stream| {
            let stream = stream.into_socket();
            let end = stream.try_clone();
            Link::new(stream, move || {
                if let Ok(end) = end {
                    let _ = end.shutdown(std::net::Shutdown::Both);
                }
            })
        });
        tell(News::Control(link));
    });
}

/// Show a screen that another device wants to have here. `byo-remote-host` waits at `path`.
pub fn here(path: PathBuf, start: ToHost, tell: Tell) {
    thread::spawn(move || match UnixStream::connect(&path) {
        Ok(stream) => Ours::over(stream, start, tell),
        Err(e) => {
            tracing::warn!("nobody waits at {}: {e}", path.display());
            tell(News::Gone(Why::Linked(Error::Lost)));
        }
    });
}
