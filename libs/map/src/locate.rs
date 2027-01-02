//! Where the computer is, from what the system has for that. Only if someone asks: once, or while they
//! follow directions.
//!
//! On Linux that is GeoClue, which asks the person, or whoever runs the desktop for them, whether we may know. What
//! it asks others itself, such as which Wi-Fi networks are around, is up to its own settings.

use crate::geo::Place;
use byo_kit::tr;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub place: Place,
    /// In meters
    pub accuracy: f64,
}

/// What is wanted
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wanted {
    Once,
    /// Again whenever it changes
    Follow,
    /// Not any more
    Stop,
}

/// On a Mac, only an app in a bundle with a reason for it (`NSLocationWhenInUseUsageDescription`)
/// can ask, and a program that was started by another one isn't that.
#[cfg(not(target_os = "linux"))]
pub fn find(_goes_on: impl Fn(Found) -> bool) -> Result<(), String> {
    Err(tr!("Your location isn’t available to this app on this system").into())
}

/// Tell where it is, and again whenever that changes, until `goes_on` says no. This takes a while.
#[cfg(target_os = "linux")]
pub fn find(goes_on: impl Fn(Found) -> bool) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = runtime.map_err(|e| e.to_string())?;
    match runtime.block_on(geoclue::find(goes_on)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(tr!("Your location can’t be determined").into()),
        Err(e) => {
            tracing::info!("no location: {e}");
            let text = e.to_string();
            let is_denied = text.contains("AccessDenied") || text.contains("not authorized");
            Err(match is_denied {
                true => tr!("This app isn’t allowed to use your location").into(),
                false => tr!(
                    "Finding your location requires GeoClue, which isn’t installed or isn’t working"
                )
                .into(),
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod geoclue {
    use std::time::{Duration, Instant};

    use zbus::fdo::PropertiesProxy;
    use zbus::names::InterfaceName;
    use zbus::{Connection, OwnedObjectPath, Variant};

    use super::{Found, Place};

    const PATIENCE: Duration = Duration::from_secs(25);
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

    /// Returns whether there was anything.
    pub async fn find(goes_on: impl Fn(Found) -> bool) -> zbus::Result<bool> {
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
        let found = wait(&bus, &of_client, interface, goes_on).await;
        // It shouldn't go on looking.
        let stop = bus.call_method(Some(NAME), client.as_str(), Some(CLIENT), "Stop", &());
        drop(stop.await);
        found
    }

    /// Until it knows something, its location is `/`. Then it is another object each time.
    async fn wait(
        bus: &Connection,
        client: &PropertiesProxy<'_>,
        interface: InterfaceName<'_>,
        goes_on: impl Fn(Found) -> bool,
    ) -> zbus::Result<bool> {
        let began = Instant::now();
        let mut last: Option<(String, Found)> = None;
        loop {
            let value = client.get(interface.clone(), "Location").await?;
            if let Variant::ObjectPath(path) = &*value
                && path.as_str() != "/"
                && last.as_ref().is_none_or(|(old, _)| old != path.as_str())
            {
                let lat = number(bus, path.as_str(), "Latitude").await?;
                let lon = number(bus, path.as_str(), "Longitude").await?;
                let accuracy = number(bus, path.as_str(), "Accuracy").await?;
                let wrong = || zbus::Error::Failure("there is no such place".into());
                let place = Place::new(lat, lon).ok_or_else(wrong)?;
                last = Some((path.as_str().to_owned(), Found { place, accuracy }));
            }
            match &last {
                // Also if it is the same, to hear whether someone still wants to know
                Some((_, found)) if !goes_on(*found) => return Ok(true),
                None if began.elapsed() > PATIENCE => return Ok(false),
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}
