//! Which side of a phone is up, from iio-sensor-proxy.

use byo::Prop;
use byo_kit::out::val;
use zbus::Connection;

use crate::bus::{Service, Source, is, txt};

const NAME: &str = "net.hadess.SensorProxy";
const PATH: &str = "/net/hadess/SensorProxy";
pub const TILT: Source = Source {
    name: NAME,
    manager: None,
    objects: &[(PATH, NAME)],
    is_lazy: false,
};

pub fn is_there(service: &Service) -> bool {
    let mut all = service.with(NAME);
    all.next()
        .is_some_and(|(_, all)| is(all, "HasAccelerometer"))
}

/// Nothing says which side is up while it lies on a table.
pub fn tilt(service: &Service) -> Option<Vec<Prop>> {
    let (_, all) = service.with(NAME).next()?;
    if !is(all, "HasAccelerometer") {
        return None;
    }
    let up = match txt(all, "AccelerometerOrientation") {
        "normal" => "top",
        "right-up" => "right",
        "bottom-up" => "bottom",
        "left-up" => "left",
        _ => return Some(Vec::new()),
    };
    Some(vec![val("up", up)])
}

/// The sensor only runs while someone wants that.
pub async fn claim(connection: Connection, wants: bool) -> zbus::Result<()> {
    let method = match wants {
        true => "ClaimAccelerometer",
        false => "ReleaseAccelerometer",
    };
    let call = connection.call_method(Some(NAME), PATH, Some(NAME), method, &());
    call.await.map(drop)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use zbus::Variant;

    use super::*;
    use crate::bus::Change;

    #[test]
    fn which_side_is_up() {
        let with = |up: &str, has: bool| {
            let props = [
                ("HasAccelerometer", Variant::from(has)),
                ("AccelerometerOrientation", Variant::from(up.to_owned())),
            ];
            let props = props.map(|(name, value)| {
                let value = value.try_into_owned().expect("it has no file in it");
                (name.to_owned(), value)
            });
            let all = HashMap::from([(NAME.to_owned(), HashMap::from(props))]);
            let mut service = Service::default();
            service.apply(Change::All([(PATH.to_owned(), all)].into()));
            service
        };
        let up = |up: &str| tilt(&with(up, true)).unwrap();
        assert_eq!(up("right-up"), [val("up", "right")]);
        assert_eq!(up("normal"), [val("up", "top")]);
        assert_eq!(up("undefined"), []);
        let without = with("normal", false);
        assert!(tilt(&without).is_none() && !is_there(&without));
        assert!(tilt(&Service::default()).is_none());
    }
}
