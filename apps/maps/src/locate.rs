//! Where the computer is, from what the system has for that. Only if someone asks, and once.
//!
//! On Linux that is GeoClue, which asks the person, or whoever runs the desktop for them, whether we may know. What
//! it asks others itself, such as which Wi-Fi networks are around, is up to its own settings.

use crate::geo::Place;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub place: Place,
    /// In meters
    pub accuracy: f64,
}

/// On a Mac, only an app in a bundle with a reason for it (`NSLocationWhenInUseUsageDescription`)
/// can ask, and a program that was started by another one isn't that.
#[cfg(not(target_os = "linux"))]
pub fn find() -> Result<Found, String> {
    Err("This system doesn’t tell apps like this one where the computer is.".into())
}

/// This takes a while.
#[cfg(target_os = "linux")]
pub fn find() -> Result<Found, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = runtime.map_err(|e| e.to_string())?;
    let found =
        runtime.block_on(async { tokio::time::timeout(geoclue::PATIENCE, geoclue::find()).await });
    match found {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(e)) => {
            tracing::info!("no location: {e}");
            let text = e.to_string();
            let is_denied = text.contains("AccessDenied") || text.contains("not authorized");
            Err(match is_denied {
                true => "The system doesn’t allow this app to know where the computer is.".into(),
                false => "This needs GeoClue, which isn’t there or doesn’t work.".into(),
            })
        }
        Err(_) => Err("It can’t be found out where the computer is.".into()),
    }
}

#[cfg(target_os = "linux")]
mod geoclue {
    use std::time::Duration;

    use zbus::fdo::PropertiesProxy;
    use zbus::names::InterfaceName;
    use zbus::{Connection, OwnedObjectPath, Variant};

    use super::{Found, Place};

    pub const PATIENCE: Duration = Duration::from_secs(25);
    const NAME: &str = "org.freedesktop.GeoClue2";
    const MANAGER: &str = "org.freedesktop.GeoClue2.Manager";
    const CLIENT: &str = "org.freedesktop.GeoClue2.Client";
    const LOCATION: &str = "org.freedesktop.GeoClue2.Location";
    /// As exact as it gets
    const EXACT: u32 = 8;

    async fn props<'a>(bus: &Connection, path: &'a str) -> zbus::Result<PropertiesProxy<'a>> {
        let proxy = PropertiesProxy::builder(bus).destination(NAME);
        proxy.path(path).build().await
    }

    async fn number(bus: &Connection, path: &str, name: &str) -> zbus::Result<f64> {
        let interface = InterfaceName::try_from(LOCATION)?;
        let value = props(bus, path).await?.get(interface, name).await?;
        match &*value {
            Variant::F64(number) => Ok(*number),
            _ => Err(zbus::Error::Failure(format!("{name} isn't a number"))),
        }
    }

    pub async fn find() -> zbus::Result<Found> {
        let bus = Connection::system().await?;
        let path = "/org/freedesktop/GeoClue2/Manager";
        let answer = bus
            .call_method(Some(NAME), path, Some(MANAGER), "GetClient", &())
            .await?;
        let client: OwnedObjectPath = answer.body().deserialize()?;
        let of_client = props(&bus, client.as_str()).await?;
        let interface = InterfaceName::try_from(CLIENT)?;
        let id = Variant::from("org.byo.Maps");
        of_client.set(interface.clone(), "DesktopId", &id).await?;
        let exact = Variant::from(EXACT);
        let level = "RequestedAccuracyLevel";
        of_client.set(interface.clone(), level, &exact).await?;
        bus.call_method(Some(NAME), client.as_str(), Some(CLIENT), "Start", &())
            .await?;
        let found = wait(&bus, &of_client, interface).await;
        // It shouldn't go on looking.
        let stop = bus.call_method(Some(NAME), client.as_str(), Some(CLIENT), "Stop", &());
        drop(stop.await);
        found
    }

    /// Until it knows something, its location is `/`.
    async fn wait(
        bus: &Connection,
        client: &PropertiesProxy<'_>,
        interface: InterfaceName<'_>,
    ) -> zbus::Result<Found> {
        loop {
            let value = client.get(interface.clone(), "Location").await?;
            if let Variant::ObjectPath(path) = &*value
                && path.as_str() != "/"
            {
                let lat = number(bus, path.as_str(), "Latitude").await?;
                let lon = number(bus, path.as_str(), "Longitude").await?;
                let accuracy = number(bus, path.as_str(), "Accuracy").await?;
                let wrong = || zbus::Error::Failure("there is no such place".into());
                return Ok(Found {
                    place: Place::new(lat, lon).ok_or_else(wrong)?,
                    accuracy,
                });
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}
