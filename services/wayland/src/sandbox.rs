//! `security-context-v1`: apps in a sandbox, such as those of Flatpak, come in through a
//! socket of their own. They don't get what would let them watch or control others.

use std::time::Duration;

use smithay::reexports::calloop::{
    self, EventSource, Poll, PostAction, Readiness, Token, TokenFactory,
};
use smithay::reexports::wayland_server::Client;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
};

use crate::state::{ClientState, State};

/// Whether a client may use what concerns other apps: the clipboard while it isn't
/// focused, panels, the list of windows, and keys.
pub fn is_trusted(client: &Client) -> bool {
    let state = client.get_data::<ClientState>();
    state.is_none_or(|s| !s.is_sandboxed)
}

/// A socket for clients that stays open if one can't come in. Otherwise that would be the end
/// of the daemon, and of all apps.
pub struct Patient<S>(pub S);

impl<S: EventSource<Ret = ()>> EventSource for Patient<S>
where
    S::Error: std::fmt::Display,
{
    type Event = S::Event;
    type Metadata = S::Metadata;
    type Ret = ();
    type Error = S::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        callback: F,
    ) -> Result<PostAction, S::Error>
    where
        F: FnMut(S::Event, &mut S::Metadata),
    {
        self.0
            .process_events(readiness, token, callback)
            .or_else(|e| {
                tracing::error!("an app can't connect: {e}");
                // It tries again at once. There are probably too many open files.
                std::thread::sleep(Duration::from_millis(50));
                Ok(PostAction::Continue)
            })
    }

    fn register(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.0.register(poll, tokens)
    }

    fn reregister(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.0.reregister(poll, tokens)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.0.unregister(poll)
    }
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        tracing::debug!("{:?} has a sandbox", context.app_id);
        let added = self
            .handle
            .insert_source(Patient(source), |stream, _, state| {
                state.add_client(stream, true);
            });
        if let Err(e) = added {
            tracing::warn!("can't listen for apps in a sandbox: {e}");
        }
    }
}

smithay::delegate_security_context!(State);
