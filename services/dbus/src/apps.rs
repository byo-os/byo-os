//! `org.freedesktop.Application`: apps that run can be told to open something, or to do one of
//! their actions, instead of being started again. `byo-apps` asks for that.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use zbus::fdo::DBusProxy;
use zbus::names::BusName;
use zbus::{Connection, Variant};

use crate::prop;

/// The object that takes `?tell-app`
pub const ID: &str = "apps";

const INTERFACE: &str = "org.freedesktop.Application";

/// `org.gnome.Text-Editor` has its object at `/org/gnome/Text_Editor`.
fn path(name: &str) -> String {
    format!("/{}", name.replace('.', "/").replace('-', "_"))
}

async fn tell(connection: &Connection, props: &[Prop]) -> zbus::Result<bool> {
    let name = prop(props, "name").unwrap_or_default();
    let Ok(bus_name) = BusName::try_from(name) else {
        return Ok(false);
    };
    // D-Bus would start it otherwise, and the orchestrator wouldn't know about it.
    let bus = DBusProxy::new(connection).await?;
    if !bus.name_has_owner(bus_name.clone()).await? {
        return Ok(false);
    }
    let path = path(name);
    // Its next window says what it is for with that.
    let context: HashMap<&str, Variant> = prop(props, "token")
        .map(|token| ["activation-token", "desktop-startup-id"].map(|name| (name, token.into())))
        .into_iter()
        .flatten()
        .collect();
    let (service, path, interface) = (Some(bus_name), path.as_str(), Some(INTERFACE));
    if let Some(action) = prop(props, "action") {
        let body = (action, Vec::<Variant>::new(), context);
        let call = connection.call_method(service, path, interface, "ActivateAction", &body);
        call.await?;
    } else if let Some(urls) = prop(props, "urls") {
        let body = (urls.lines().collect::<Vec<_>>(), context);
        let call = connection.call_method(service, path, interface, "Open", &body);
        call.await?;
    } else {
        let body = (context,);
        let call = connection.call_method(service, path, interface, "Activate", &body);
        call.await?;
    }
    Ok(true)
}

pub fn request(out: SharedOut, connection: Connection, seq: u64, props: Vec<Prop>) {
    // It may take a while.
    tokio::spawn(async move {
        let error = match tell(&connection, &props).await {
            Ok(true) => None,
            Ok(false) => Some("not-running"),
            Err(e) => {
                tracing::info!("can't tell an app: {e}");
                Some("failed")
            }
        };
        let error: Vec<Prop> = error.map(|e| val("error", e)).into_iter().collect();
        out.batch(|em| em.response("tell-app", seq, &error));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn paths() {
        assert_eq!(
            super::path("org.gnome.Text-Editor"),
            "/org/gnome/Text_Editor"
        );
    }
}
