//! Asking `byo-devices` for streams from any thread, and the IDs of devices, for the programs about other computers and screens.

use byo_kit::out::SharedOut;
use byo_peers::Asker;

/// Whoever reads what comes has to give it to [`Asker::hear`].
pub fn asker(out: SharedOut) -> Asker {
    Asker::new(move |kind, seq, to, props| out.batch(|em| em.request(kind, seq, to, props)))
}

/// IDs of devices are in names of files and commands.
pub fn is_device(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(is_fine)
}

/// The ID of a device from that of its object, such as `devices:abc`
pub fn device_of(object: &str) -> Option<&str> {
    let id = object.rsplit(':').next()?;
    is_device(id).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_of_devices() {
        assert_eq!(device_of("devices:a-B_1"), Some("a-B_1"));
        for wrong in ["", "devices:", "-oProxy", "a b", "a'b", "a%b", "../a"] {
            assert_eq!(device_of(wrong), None, "{wrong}");
        }
        assert!(!is_device(&"a".repeat(65)));
    }
}
