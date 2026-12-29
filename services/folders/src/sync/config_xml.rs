//! Syncthing's settings, before it is started. With those that it makes itself, it would tell the world that it is there, let
//! others relay its data, and ask for updates.

use std::io;

use quick_xml::events::{BytesText, Event};
use quick_xml::{Reader, Writer};

const HOME_FREE: &str = "minHomeDiskFree";

/// All that isn't here stays as Syncthing wants it.
fn options(port: u16) -> Vec<(&'static str, String)> {
    let all = [
        ("globalAnnounceEnabled", "false"),
        ("localAnnounceEnabled", "false"),
        ("relaysEnabled", "false"),
        ("natEnabled", "false"),
        ("stunKeepaliveStartS", "0"),
        ("announceLANAddresses", "false"),
        ("urAccepted", "-1"),
        ("crashReportingEnabled", "false"),
        ("autoUpgradeIntervalH", "0"),
        ("startBrowser", "false"),
        ("reconnectionIntervalS", "10"),
        // All that it connects to is on this computer, where it wouldn't have any limits otherwise.
        ("limitBandwidthInLan", "true"),
        ("keepTemporariesH", "168"),
        ("setLowPriority", "true"),
        // In MB. It wants 1 % of the disk otherwise, which is a lot on large ones.
        (HOME_FREE, "500"),
    ];
    let mut all: Vec<_> = all.map(|(k, v)| (k, v.to_owned())).to_vec();
    all.push(("listenAddress", format!("tcp4://127.0.0.1:{port}")));
    all
}

fn wrong(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("config.xml: {e}"))
}

/// The file with our settings, where Syncthing listens at `port` for us, and answers whoever knows `key`
pub fn edit(text: &str, port: u16, key: &str) -> io::Result<String> {
    let mut reader = Reader::from_str(text);
    let mut writer = Writer::new(Vec::new());
    let mut path: Vec<String> = Vec::new();
    let mut left = options(port);
    let known: Vec<&str> = left.iter().map(|(k, _)| *k).collect();
    let mut key = Some(key);
    // How deep we are in something that is left out
    let mut skipped = 0;
    loop {
        let event = reader.read_event().map_err(wrong)?;
        let name = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if skipped > 0 {
            match event {
                Event::Start(_) => skipped += 1,
                Event::End(_) => skipped -= 1,
                Event::Eof => return Err(wrong("it ends in the middle")),
                _ => {}
            }
            continue;
        }
        let is_ours = |tag: &str| match path.last().map(String::as_str) {
            Some("options") => path.len() == 2 && known.contains(&tag),
            Some("gui") => path.len() == 2 && tag == "apikey",
            _ => false,
        };
        match &event {
            Event::Start(start) if is_ours(&name(start.name().as_ref())) => {
                skipped = 1;
                continue;
            }
            Event::Empty(start) if is_ours(&name(start.name().as_ref())) => continue,
            Event::Start(start) => path.push(name(start.name().as_ref())),
            Event::End(_) => {
                // Ours come at the end of what they are in.
                match (path.len(), path.last().map(String::as_str)) {
                    (2, Some("options")) => {
                        for (name, value) in left.drain(..) {
                            let mut tag = writer.create_element(name);
                            if name == HOME_FREE {
                                tag = tag.with_attribute(("unit", "MB"));
                            }
                            tag.write_text_content(BytesText::new(&value))?;
                        }
                    }
                    (2, Some("gui")) => {
                        if let Some(key) = key.take() {
                            let tag = writer.create_element("apikey");
                            tag.write_text_content(BytesText::new(key))?;
                        }
                    }
                    _ => {}
                }
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
        writer.write_event(event)?;
    }
    if !left.is_empty() || key.is_some() {
        // It would run with settings that nobody has chosen.
        return Err(wrong("something is missing"));
    }
    String::from_utf8(writer.into_inner()).map_err(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"<configuration version="37">
    <device id="A" name="x &amp; y"><address>dynamic</address></device>
    <gui enabled="true"><address>127.0.0.1:8384</address><apikey>old</apikey></gui>
    <options>
        <listenAddress>default</listenAddress>
        <listenAddress>quic://0.0.0.0:1</listenAddress>
        <globalAnnounceEnabled>true</globalAnnounceEnabled>
        <urUniqueID></urUniqueID>
        <minHomeDiskFree unit="%">1</minHomeDiskFree>
        <maxSendKbps>7</maxSendKbps>
    </options>
    <defaults><folder id=""><relaysEnabled>x</relaysEnabled></folder></defaults>
</configuration>"#;

    #[test]
    fn everything_public_is_off() {
        let new = edit(TEXT, 41001, "secret").unwrap();
        let has = |text: &str| new.matches(text).count();
        assert_eq!(
            has("<listenAddress>tcp4://127.0.0.1:41001</listenAddress>"),
            1
        );
        assert_eq!(has("listenAddress>"), 2);
        assert_eq!(
            has("<globalAnnounceEnabled>false</globalAnnounceEnabled>"),
            1
        );
        assert_eq!(has("<relaysEnabled>false</relaysEnabled>"), 1);
        assert_eq!(
            has(r#"<minHomeDiskFree unit="MB">500</minHomeDiskFree>"#),
            1
        );
        assert_eq!(has("<apikey>secret</apikey>"), 1);
        assert_eq!(has(">old<"), 0);
        // The rest stays.
        assert_eq!(has("<maxSendKbps>7</maxSendKbps>"), 1);
        assert_eq!(has(r#"name="x &amp; y""#), 1);
        assert_eq!(has("<relaysEnabled>x</relaysEnabled>"), 1);
        // Doing it again only changes what is different.
        assert_eq!(edit(&new, 41001, "secret").unwrap(), new);
    }

    #[test]
    fn files_that_make_no_sense() {
        for wrong in [
            "",
            "<configuration/>",
            "<configuration><options>",
            "x",
            "<a></b>",
        ] {
            assert!(edit(wrong, 1, "k").is_err(), "{wrong}");
        }
    }
}
