//! `security-context-v1`: apps in a sandbox, such as those of Flatpak, come in through a
//! socket of their own. They don't get what would let them watch or control others.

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

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        tracing::debug!("{:?} has a sandbox", context.app_id);
        let added = self.handle.insert_source(source, |stream, _, state| {
            state.add_client(stream, true);
        });
        if let Err(e) = added {
            tracing::warn!("can't listen for apps in a sandbox: {e}");
        }
    }
}

smithay::delegate_security_context!(State);
