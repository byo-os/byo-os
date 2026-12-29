//! What PipeWire is told: one process of it for each direction, so that the sound ends when the process does. It only talks to
//! us, on this computer. We carry its packets to the other device, encrypted.

use std::fmt::Write as _;

use crate::messages::Codec;

/// What a program does with sound
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Loudspeakers that people can choose here, and that are somewhere else
    Loudspeakers,
    /// Plays what comes
    Play,
    /// Records the microphone of this computer
    Record,
    /// A microphone that people can choose here, and that is somewhere else
    Microphone,
}

impl Part {
    /// Whether it gives us packets, or takes them
    pub fn gives(self) -> bool {
        matches!(self, Self::Loudspeakers | Self::Record)
    }

    fn class(self) -> &'static str {
        match self {
            Self::Loudspeakers => "Audio/Sink",
            Self::Play => "Stream/Output/Audio",
            Self::Record => "Stream/Input/Audio",
            Self::Microphone => "Audio/Source",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub part: Part,
    /// Which program it is. Each has another one, also if it only has other settings.
    pub number: u64,
    /// The ID of the other device. PipeWire remembers by that which loudspeakers someone has chosen.
    pub device: String,
    /// The name of the other device
    pub label: String,
    pub codec: Codec,
    /// How much sound to keep ready, in milliseconds, for those that take packets
    pub latency: u32,
}

/// A packet has so many milliseconds of sound.
pub fn packet_time(codec: Codec) -> u32 {
    match codec {
        Codec::Opus => 10,
        // More wouldn't fit into one.
        Codec::Pcm => 5,
    }
}

/// Names of devices come from others, and quotes would end the string that this is in.
fn quoted(label: &str) -> String {
    let is_good = |c: &char| !c.is_control() && !matches!(c, '"' | '\\' | '$');
    let label: String = label.chars().filter(is_good).take(60).collect();
    let label = match label.trim() {
        "" => "Device",
        label => label,
    };
    format!("\"{label}\"")
}

impl Config {
    pub fn text(&self, port: u16) -> String {
        let (media, format) = match self.codec {
            Codec::Opus => ("opus", ""),
            Codec::Pcm => ("audio", " audio.format = \"S16BE\""),
        };
        let class = self.part.class();
        let label = quoted(&self.label);
        let is_good = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let device: String = self.device.chars().filter(is_good).take(128).collect();
        let kind = match self.part {
            Part::Loudspeakers => "to",
            Part::Play => "from",
            Part::Record => "record",
            Part::Microphone => "microphone",
        };
        let sound = format!(
            "sess.media = \"{media}\"{format} audio.rate = 48000 audio.channels = 2 audio.position = [ FL FR ]"
        );
        let props = format!(
            "stream.props = {{ node.name = \"byo-{kind}-{device}\" node.description = {label} media.class = \"{class}\" }}"
        );
        let mut text = String::from(
            "context.properties = { log.level = 1 }\n\
             context.spa-libs = {\n  \
               audio.convert.* = audioconvert/libspa-audioconvert\n  \
               support.* = support/libspa-support\n\
             }\n\
             context.modules = [\n  \
               { name = libpipewire-module-rt flags = [ ifexists nofail ] }\n  \
               { name = libpipewire-module-protocol-native }\n  \
               { name = libpipewire-module-client-node }\n  \
               { name = libpipewire-module-adapter }\n",
        );
        let module = match self.part.gives() {
            true => format!(
                "libpipewire-module-rtp-sink args = {{\n    \
                   source.ip = \"127.0.0.1\" destination.ip = \"127.0.0.1\" destination.port = {port}\n    \
                   {sound}\n    rtp.ptime = {} net.mtu = 1100\n",
                packet_time(self.codec)
            ),
            false => format!(
                "libpipewire-module-rtp-source args = {{\n    \
                   source.ip = \"127.0.0.1\" source.port = {port} sess.latency.msec = {}\n    \
                   {sound}\n    stream.may-pause = true\n",
                self.latency
            ),
        };
        let _ = writeln!(text, "  {{ name = {module}    {props} }} }}\n]");
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(part: Part, label: &str) -> String {
        let config = Config {
            part,
            number: 7,
            device: "d1\"".into(),
            label: label.into(),
            codec: Codec::Opus,
            latency: 60,
        };
        config.text(47010)
    }

    fn is_balanced(text: &str) -> bool {
        let count = |c: char| text.chars().filter(|x| *x == c).count();
        count('{') == count('}') && count('[') == count(']') && count('"') % 2 == 0
    }

    #[test]
    fn both_directions() {
        let sink = config(Part::Loudspeakers, "Office");
        assert!(sink.contains("rtp-sink") && sink.contains("destination.port = 47010"));
        assert!(sink.contains("node.description = \"Office\" media.class = \"Audio/Sink\""));
        let source = config(Part::Play, "Laptop");
        assert!(source.contains("rtp-source") && source.contains("sess.latency.msec = 60"));
        assert!(source.contains("node.name = \"byo-from-d1\""));
        for text in [&sink, &source] {
            assert!(is_balanced(text), "{text}");
            // Nobody else in the network gets to it.
            assert!(!text.contains("0.0.0.0") && text.contains("source.ip = \"127.0.0.1\""));
        }
    }

    #[test]
    fn names_stay_names() {
        let bad = "x\" media.class = \"y\\\n} ] ${HOME}";
        let text = config(Part::Play, bad);
        assert_eq!(
            text.lines().count(),
            config(Part::Play, "a").lines().count()
        );
        assert!(
            text.contains("node.description = \"x media.class = y} ] {HOME}\""),
            "{text}"
        );
        assert!(config(Part::Play, "\"\n").contains("\"Device\""));
    }
}
