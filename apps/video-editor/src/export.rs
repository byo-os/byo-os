//! What can be made of a project, and the arguments for `ffmpeg` that do it.
//!
//! Each clip becomes exactly as many pictures and samples as there are between two moments of the whole, which are
//! counted from its start. So nothing adds up, and picture and sound are still together after hundreds of clips
//! with other rates.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::geometry::fit;
use crate::media::{Library, Media, Video, name_of};
use crate::project::{Clip, Project};
use crate::time::{Rate, SECOND, Time};
use crate::tools::{Abilities, FILES_ONLY, less};
use byo_kit::{tr, tr_later, trn};

/// Samples per second of all sound that is encoded
const SAMPLES: i64 = 48_000;

/// Each clip is a file of its own for `ffmpeg`, with a decoder.
const MOST_CLIPS: usize = 200;

/// What is read after the end of a clip, as filters need a bit more to begin with
const MORE: Time = Time(SECOND / 5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Good,
    Web,
    Small,
    Gif,
    Sound,
    Copy,
}

/// Its name in settings, what it is called, and what it is for
pub const PRESETS: [(Preset, &str, &str); 6] = [
    (
        Preset::Good,
        "good",
        tr_later!("High quality, almost no visible loss"),
    ),
    (Preset::Web, "web", tr_later!("Web, plays everywhere")),
    (Preset::Small, "small", tr_later!("Smallest file size")),
    (Preset::Gif, "gif", tr_later!("Animated GIF, without sound")),
    (Preset::Sound, "sound", tr_later!("Audio only")),
    (
        Preset::Copy,
        "copy",
        tr_later!("Without encoding, fast and lossless"),
    ),
];

impl Preset {
    pub fn from_name(name: &str) -> Option<Self> {
        let found = PRESETS.iter().find(|(_, n, _)| *n == name);
        found.map(|(preset, ..)| *preset)
    }

    pub fn name(self) -> &'static str {
        let found = PRESETS.iter().find(|(p, ..)| *p == self);
        found.map_or("", |(_, name, _)| name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
    Vp9,
}

pub const CODECS: [(Codec, &str, &str); 4] = [
    (Codec::H264, "h264", tr_later!("H.264 (most compatible)")),
    (Codec::Hevc, "hevc", tr_later!("HEVC (about half the size)")),
    (Codec::Av1, "av1", tr_later!("AV1 (even smaller, but slow)")),
    (Codec::Vp9, "vp9", "VP9"),
];

impl Codec {
    pub fn from_name(name: &str) -> Option<Self> {
        let found = CODECS.iter().find(|(_, n, _)| *n == name);
        found.map(|(codec, ..)| *codec)
    }

    pub fn name(self) -> &'static str {
        let found = CODECS.iter().find(|(c, ..)| *c == self);
        found.map_or("", |(_, name, _)| name)
    }

    /// Those that need no special hardware, the best first
    fn software(self) -> &'static [&'static str] {
        match self {
            Self::H264 => &["libx264", "libopenh264"],
            Self::Hevc => &["libx265"],
            Self::Av1 => &["libsvtav1", "libaom-av1"],
            Self::Vp9 => &["libvpx-vp9"],
        }
    }

    fn hardware(self) -> &'static [&'static str] {
        match self {
            Self::H264 => &["h264_videotoolbox", "h264_nvenc", "h264_vaapi"],
            Self::Hevc => &["hevc_videotoolbox", "hevc_nvenc", "hevc_vaapi"],
            Self::Av1 => &["av1_nvenc", "av1_vaapi"],
            Self::Vp9 => &["vp9_vaapi"],
        }
    }

    pub fn is_there(self, abilities: &Abilities) -> bool {
        self.software().iter().any(|e| abilities.has(e))
    }

    /// Bits for the same quality, compared to H.264
    fn share(self) -> f64 {
        match self {
            Self::H264 => 1.0,
            Self::Hevc => 0.6,
            Self::Av1 => 0.5,
            Self::Vp9 => 0.65,
        }
    }
}

/// What picture and sound are together in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    Webm,
}

pub const CONTAINERS: [(Container, &str, &str); 4] = [
    (Container::Mp4, "mp4", "MP4"),
    (Container::Mov, "mov", tr_later!("QuickTime (MOV)")),
    (Container::Mkv, "mkv", tr_later!("Matroska (MKV)")),
    (Container::Webm, "webm", "WebM"),
];

impl Container {
    pub fn from_name(name: &str) -> Option<Self> {
        let found = CONTAINERS.iter().find(|(_, n, _)| *n == name);
        found.map(|(container, ..)| *container)
    }

    /// Also how files of it end
    pub fn name(self) -> &'static str {
        let found = CONTAINERS.iter().find(|(c, ..)| *c == self);
        found.map_or("", |(_, name, _)| name)
    }

    fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "matroska",
            Self::Webm => "webm",
        }
    }

    pub fn can_have(self, codec: Codec) -> bool {
        match self {
            Self::Mkv => true,
            Self::Webm => matches!(codec, Codec::Av1 | Codec::Vp9),
            Self::Mp4 => codec != Codec::Vp9,
            Self::Mov => matches!(codec, Codec::H264 | Codec::Hevc),
        }
    }

    /// The one that a file has, if it can also be cut without encoding
    fn of(media: &Media) -> Option<Self> {
        let names = &media.format;
        let end = media.path.extension().unwrap_or_default();
        let end = end.to_string_lossy().to_lowercase();
        match () {
            _ if names.contains("mov") && end == "mov" => Some(Self::Mov),
            _ if names.contains("mov") => Some(Self::Mp4),
            _ if names.contains("matroska") && end == "webm" => Some(Self::Webm),
            _ if names.contains("matroska") => Some(Self::Mkv),
            _ => None,
        }
    }
}

/// Files with sound only
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    Aac,
    Mp3,
    Opus,
    Flac,
    Wav,
    /// As it is in the file, without encoding
    Same,
}

/// Its name, what it is called, how files of it end, the muxer and the encoder
type SoundFormat = (
    SoundKind,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

pub const SOUNDS: [SoundFormat; 6] = [
    (SoundKind::Aac, "aac", "AAC", "m4a", "ipod", "aac"),
    (SoundKind::Mp3, "mp3", "MP3", "mp3", "mp3", "libmp3lame"),
    (SoundKind::Opus, "opus", "Opus", "opus", "opus", "libopus"),
    (
        SoundKind::Flac,
        "flac",
        tr_later!("FLAC (lossless)"),
        "flac",
        "flac",
        "flac",
    ),
    (
        SoundKind::Wav,
        "wav",
        tr_later!("WAV (lossless)"),
        "wav",
        "wav",
        "pcm_s16le",
    ),
    (
        SoundKind::Same,
        "same",
        tr_later!("Same as original"),
        "",
        "",
        "copy",
    ),
];

impl SoundKind {
    pub fn from_name(name: &str) -> Option<Self> {
        SOUNDS.iter().find(|s| s.1 == name).map(|s| s.0)
    }

    fn format(self) -> &'static SoundFormat {
        let found = SOUNDS.iter().find(|s| s.0 == self);
        found.unwrap_or(&SOUNDS[0])
    }

    pub fn name(self) -> &'static str {
        self.format().1
    }

    pub fn has_loss(self) -> bool {
        matches!(self, Self::Aac | Self::Mp3 | Self::Opus)
    }
}

/// How sound of a codec can be saved without encoding it: how the file ends, and the muxer
fn file_of(codec: &str) -> Option<(&'static str, &'static str)> {
    Some(match codec {
        "aac" | "alac" => ("m4a", "ipod"),
        "mp3" => ("mp3", "mp3"),
        "opus" => ("opus", "opus"),
        "vorbis" => ("ogg", "ogg"),
        "flac" => ("flac", "flac"),
        "ac3" => ("ac3", "ac3"),
        "eac3" => ("eac3", "eac3"),
        "pcm_s16le" | "pcm_s24le" | "pcm_f32le" => ("wav", "wav"),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub preset: Preset,
    pub container: Container,
    pub codec: Codec,
    /// From 0 to 100
    pub quality: i64,
    /// How large the file should be, in millions of bytes, instead of a quality
    pub megabytes: Option<i64>,
    /// How long the shorter side is at most
    pub side: Option<u32>,
    /// Another number of pictures per second than what the clips have
    pub rate: Option<Rate>,
    pub sound: SoundKind,
    /// Thousands of bits per second for sound
    pub sound_bits: i64,
    /// Use what the graphics card has for it, if there is something
    pub uses_hardware: bool,
}

impl Options {
    pub fn of(preset: Preset, uses_hardware: bool) -> Self {
        let good = Self {
            preset,
            container: Container::Mp4,
            codec: Codec::H264,
            quality: 80,
            megabytes: None,
            side: None,
            rate: None,
            sound: SoundKind::Aac,
            sound_bits: 192,
            uses_hardware,
        };
        match preset {
            Preset::Good | Preset::Sound | Preset::Copy => good,
            Preset::Web => Self {
                quality: 62,
                side: Some(1080),
                sound_bits: 160,
                ..good
            },
            // Hardware is fast, but makes larger files.
            Preset::Small => Self {
                codec: Codec::Hevc,
                quality: 45,
                side: Some(720),
                sound_bits: 96,
                uses_hardware: false,
                ..good
            },
            Preset::Gif => Self {
                side: Some(360),
                rate: Some(Rate::new(12, 1)),
                ..good
            },
        }
    }

    /// Have what this `ffmpeg` can do, and what fits together.
    pub fn repair(&mut self, abilities: &Abilities) {
        if !self.codec.is_there(abilities) {
            let mut there = CODECS.iter().filter(|c| c.0.is_there(abilities));
            if let Some((codec, ..)) = there.next() {
                self.codec = *codec;
            }
        }
        if !self.container.can_have(self.codec) {
            self.container = match self.codec {
                Codec::Vp9 => Container::Webm,
                _ => Container::Mp4,
            };
        }
    }

    /// The sound that a video has
    fn video_sound(&self) -> SoundKind {
        match self.container {
            Container::Webm => SoundKind::Opus,
            _ => SoundKind::Aac,
        }
    }

    /// Which encoders to try, one after the other
    pub fn encoders(&self, abilities: &Abilities) -> Vec<&'static str> {
        if matches!(self.preset, Preset::Gif | Preset::Sound | Preset::Copy) {
            return vec![""];
        }
        // An exact size needs two runs, which hardware can't do.
        let has_hardware = self.uses_hardware && self.megabytes.is_none();
        let hardware = self.codec.hardware().iter().filter(|_| has_hardware);
        let all = hardware.chain(self.codec.software());
        all.copied().filter(|e| abilities.has(e)).collect()
    }
}

pub fn is_hardware(encoder: &str) -> bool {
    ["_videotoolbox", "_nvenc", "_vaapi"]
        .iter()
        .any(|e| encoder.ends_with(e))
}

/// What comes out: how large the picture is, and how many there are
pub fn output(project: &Project, library: &Library, options: &Options) -> ((u32, u32), Rate) {
    let canvas = project.canvas(library);
    let short = canvas.0.min(canvas.1);
    let scale = options
        .side
        .map_or(1.0, |s| f64::from(s) / f64::from(short));
    let side = |side: u32| (((f64::from(side) * scale / 2.0).round() * 2.0) as u32).max(2);
    let size = match scale < 1.0 {
        true => (side(canvas.0), side(canvas.1)),
        false => canvas,
    };
    let rate = project.rate(library);
    let rate = options
        .rate
        .filter(|r| r.value() < rate.value())
        .unwrap_or(rate);
    (size, rate)
}

/// How the result should end, without the dot
pub fn ending(project: &Project, library: &Library, options: &Options) -> &'static str {
    let first = project
        .clips
        .first()
        .and_then(|c| Some((c, library.get(&c.path)?)));
    match (options.preset, options.sound) {
        (Preset::Gif, _) => "gif",
        (Preset::Sound, SoundKind::Same) => {
            let codec = first.and_then(|(clip, media)| media.audios.get(clip.track));
            codec.and_then(|a| file_of(&a.codec)).map_or("mka", |f| f.0)
        }
        (Preset::Sound, kind) => kind.format().3,
        (Preset::Copy, _) => {
            let container = first.and_then(|(_, media)| Container::of(media));
            container.map_or("mkv", Container::name)
        }
        _ => options.container.name(),
    }
}

// -- How large it will be ---------------------------------------------------------------

/// The number that x264 has for a quality. Less is better, and six more are half of the bits.
fn crf(quality: i64) -> f64 {
    38.0 - quality.clamp(0, 100) as f64 * 0.24
}

/// Bits per second for the picture, more or less
fn video_bits(project: &Project, library: &Library, options: &Options) -> f64 {
    let ((width, height), rate) = output(project, library, options);
    let pixels = f64::from(width) * f64::from(height);
    // Large pictures need less for each pixel, and so do many in a second.
    let detail = 0.07 * (2_073_600.0 / pixels).powf(0.25);
    let pictures = 30.0 * (rate.value() / 30.0).powf(0.6);
    let quality = 2_f64.powf((23.0 - crf(options.quality)) / 6.0);
    let bits = pixels * detail * pictures * quality * options.codec.share();
    // It won't need much more than what there was, whatever that is of.
    let seconds = project.length().seconds().max(0.001);
    let source = project.clips.iter().filter_map(|clip| {
        let media = library.get(&clip.path)?;
        let (w, h) = media.size()?;
        let part = (pixels / (w * h)).min(1.0);
        Some(media.bits() * part * clip.length().seconds())
    });
    bits.min(source.sum::<f64>() / seconds * 1.3)
}

/// About how many bytes the result will have
pub fn estimate(project: &Project, library: &Library, options: &Options) -> f64 {
    let seconds = project.length().seconds();
    let has_sound = project.has_sound(library);
    let sound = match has_sound {
        true => options.sound_bits as f64 * 1000.0,
        false => 0.0,
    };
    let bits = match options.preset {
        Preset::Gif => {
            let ((width, height), rate) = output(project, library, options);
            f64::from(width) * f64::from(height) * rate.value() * 2.4
        }
        Preset::Sound => match options.sound {
            SoundKind::Wav => (SAMPLES * 32) as f64,
            SoundKind::Flac => (SAMPLES * 32) as f64 * 0.55,
            SoundKind::Same => {
                let clip = project.clips.first();
                let audio = clip.and_then(|c| library.get(&c.path)?.audios.get(c.track));
                audio.map_or(0, |a| a.bits).max(64_000) as f64
            }
            _ => sound,
        },
        Preset::Copy => {
            let clips = project.clips.iter();
            let bits =
                clips.filter_map(|c| Some(library.get(&c.path)?.bits() * c.length().seconds()));
            bits.sum::<f64>() / seconds.max(0.001)
        }
        _ => match options.megabytes {
            Some(megabytes) => return megabytes as f64 * 1e6,
            None => video_bits(project, library, options) + sound,
        },
    };
    bits * seconds / 8.0 * 1.01
}

// -- Without encoding -------------------------------------------------------------------

/// Where something begins that is only copied: the clip, where it should, and where it does
#[derive(Debug, Clone, PartialEq)]
pub struct Copied {
    pub clip: Clip,
    /// The first picture that doesn't need others before it
    pub from: Time,
}

/// What a project becomes without encoding, or why that isn't possible
pub fn copied(project: &Project, library: &Library) -> Result<Vec<Copied>, String> {
    let clips = project.joined();
    let first = clips.first().ok_or(tr!("There’s nothing to export."))?;
    let media = library
        .get(&first.path)
        .ok_or_else(|| missing(&first.path))?;
    let no = |why: &str| Err(why.to_owned());
    if clips.iter().any(|c| c.path != first.path) {
        return no(tr!(
            "Combining clips from different files requires encoding."
        ));
    }
    if clips.iter().any(|c| c.track != first.track) {
        return no(tr!("The clips use different audio tracks."));
    }
    if clips.iter().any(|c| !c.is_plain()) {
        return no(tr!(
            "Cropping, rotation, fades, and speed or volume changes require encoding."
        ));
    }
    if project.sound.is_some() {
        return no(tr!("Added audio requires encoding."));
    }
    let Some(video) = &media.video else {
        return no(tr!(
            "This project has no picture. Choose “Audio only” instead."
        ));
    };
    if Container::of(media).is_none() {
        return no(tr!("This format can’t be cut precisely without encoding."));
    }
    if clips.len() > 1 && video.is_turned {
        return no(tr!("Combining clips of a rotated video requires encoding."));
    }
    if media.keys.is_empty() {
        return no(tr!("Still checking where this video can be cut."));
    }
    let copied = clips.into_iter().map(|clip| {
        let mut keys = media.keys.iter().rev();
        // Less than a picture later is still the same one, as files don't all begin at 0.
        let key = keys.find(|k| **k < clip.from + media.least());
        let key = key.or(media.keys.first());
        let from = key.copied().unwrap_or_default().min(clip.to);
        Copied { clip, from }
    });
    Ok(copied.collect())
}

/// What people have to know about that
pub fn note(copied: &[Copied]) -> String {
    let off = |c: &&Copied| (c.clip.from - c.from).0.abs() > SECOND / 20;
    let all: Vec<_> = copied.iter().filter(off).collect();
    let Some(one) = all.first() else {
        return tr!("All cuts are exact.").to_owned();
    };
    let more = (one.clip.from - one.from).seconds();
    let way = if more > 0.0 { "earlier" } else { "later" };
    let much = byo_kit::formats::number(more.abs(), 1);
    let (there, wanted) = (one.from.show(), one.clip.from.show());
    let text = match (all.len(), copied.len()) {
        (1, 1) => tr!(
            "The video will start {much} s {way, select, earlier {earlier} other {later}}, at {there} instead of \
             {wanted}.",
            much,
            way,
            there,
            wanted
        ),
        (1, _) => tr!(
            "One clip will start {much} s {way, select, earlier {earlier} other {later}}, at {there} instead of \
             {wanted}.",
            much,
            way,
            there,
            wanted
        ),
        (count, _) => trn!(
            "{count} clip will start earlier than you cut it. The first one starts {much} s {way, select, earlier \
             {earlier} other {later}}, at {there} instead of {wanted}.",
            "{count} clips will start earlier than you cut them. The first one starts {much} s {way, select, earlier \
             {earlier} other {later}}, at {there} instead of {wanted}.",
            count,
            much,
            way,
            there,
            wanted
        ),
    };
    format!("{text} {}", tr!("Exact cuts require encoding."))
}

/// Why the sound can't be taken out as it is, if so
pub fn same_sound(project: &Project, library: &Library) -> Result<(), String> {
    let clips = project.joined();
    let [clip] = &clips[..] else {
        return Err(tr!("Combining several clips requires encoding.").to_owned());
    };
    let has_fades = clip.fade_in > Time::ZERO || clip.fade_out > Time::ZERO;
    if clip.speed != 100 || clip.volume != 100 || has_fades {
        return Err(tr!("Fades and speed or volume changes require encoding.").to_owned());
    }
    if project.sound.is_some() || clip.is_mute || !project.has_own_sound {
        return Err(tr!("The project’s audio differs from the file’s audio.").to_owned());
    }
    let media = library.get(&clip.path).ok_or_else(|| missing(&clip.path))?;
    let audio = media
        .audios
        .get(clip.track)
        .ok_or(tr!("This clip has no audio."))?;
    match file_of(&audio.codec) {
        Some(_) => Ok(()),
        None => Err(tr!(
            "No audio format supports {codec}.",
            codec = audio.codec
        )),
    }
}

fn missing(path: &Path) -> String {
    tr!("“{name}” no longer exists.", name = name_of(path))
}

// -- Arguments ------------------------------------------------------------------------------

/// One run of `ffmpeg`
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub args: Vec<OsString>,
    /// How long what it writes is
    pub length: Time,
    /// How much of the work it is, of all of them together
    pub share: f64,
}

/// All that has to be done, one after the other
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Files that have to be there before: what is in them
    pub files: Vec<(PathBuf, String)>,
    pub steps: Vec<Step>,
    /// Files that nobody needs afterwards
    pub leftovers: Vec<PathBuf>,
}

/// Arguments that are being put together
#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn add<S: Into<OsString>>(&mut self, all: impl IntoIterator<Item = S>) -> &mut Self {
        self.0.extend(all.into_iter().map(Into::into));
        self
    }

    fn file(&mut self, path: &Path) -> &mut Self {
        self.add(FILES_ONLY).add(["-i"]).add([path])
    }
}

/// How something is written to a file next to `to`, which gets the name of that at the end
pub fn plan(
    project: &Project,
    library: &Library,
    options: &Options,
    encoder: &str,
    abilities: &Abilities,
    to: &Path,
) -> Result<Plan, String> {
    if project.clips.is_empty() {
        return Err(tr!("There’s nothing to export.").to_owned());
    }
    if let Some(path) = project.paths().iter().find(|p| !library.contains_key(*p)) {
        return Err(missing(path));
    }
    if project.joined().len() > MOST_CLIPS && options.preset != Preset::Copy {
        return Err(tr!(
            "You can export up to {most} clips at once. Export the project in parts, then \
             combine them.",
            most = MOST_CLIPS
        ));
    }
    match (options.preset, options.sound) {
        (Preset::Copy, _) => copy(project, library, to),
        (Preset::Sound, SoundKind::Same) => copy_sound(project, library, to),
        (Preset::Sound, kind) => only_sound(project, library, options, (kind, abilities), to),
        (Preset::Gif, _) => gif(project, library, options, abilities, to),
        _ => video(project, library, options, (encoder, abilities), to),
    }
}

/// How to begin a bit before a key frame, so that `ffmpeg` really takes that one. It looks for times of decoding
/// in some files, which are before those of showing.
fn seek(from: Time, container: Container) -> Time {
    match container {
        Container::Mp4 | Container::Mov => from + Time(SECOND / 2000),
        Container::Mkv | Container::Webm => from + Time(SECOND * 135 / 1000),
    }
}

fn copy(project: &Project, library: &Library, to: &Path) -> Result<Plan, String> {
    let all = copied(project, library)?;
    let first = &all[0].clip;
    let media = &library[&first.path];
    let container = Container::of(media).unwrap_or(Container::Mkv);
    let has_sound = project.has_own_sound && first.track < media.audios.len();
    let piece = |one: &Copied, args: &mut Args| {
        let from = seek(one.from, container);
        args.add(["-ss", &from.decimal()]).file(&media.path);
        // How long it is counts from there.
        let length = (one.clip.to - from).max(Time(SECOND / 1000));
        args.add(["-t", &length.decimal(), "-map", "0:V:0"]);
        if has_sound {
            args.add(["-map", &format!("0:a:{}", first.track)]);
        }
        args.add(["-c", "copy", "-avoid_negative_ts", "make_zero"]);
        args.add(["-map_chapters", "-1"]);
        length
    };
    let end = |args: &mut Args| {
        if media.video.as_ref().is_some_and(|v| v.codec == "hevc") && is_mp4(container) {
            args.add(["-tag:v", "hvc1"]);
        }
        if is_mp4(container) {
            args.add(["-movflags", "+faststart"]);
        }
        args.add(["-f", container.muxer()]).add([to]);
    };
    if let [one] = &all[..] {
        let mut args = Args::default();
        let length = piece(one, &mut args);
        end(&mut args);
        let steps = vec![Step {
            args: args.0,
            length,
            share: 1.0,
        }];
        return Ok(Plan {
            steps,
            ..Plan::default()
        });
    }
    let mut plan = Plan::default();
    let mut list = String::from("ffconcat version 1.0\n");
    let mut length = Time::ZERO;
    let share = 0.5 / all.len() as f64;
    for (i, one) in all.iter().enumerate() {
        let mut args = Args::default();
        let part = beside(to, &format!("{i}"));
        let long = piece(one, &mut args);
        args.add(["-f", container.muxer()]).add([&part]);
        plan.steps.push(Step {
            args: args.0,
            length: long,
            share,
        });
        list += &format!("file {}\n", quoted(&part)?);
        plan.leftovers.push(part);
        length = length + long;
    }
    let list_file = beside(to, "list");
    let mut args = Args::default();
    args.add(["-f", "concat", "-safe", "0"]).file(&list_file);
    args.add(["-map", "0", "-c", "copy"]);
    end(&mut args);
    plan.steps.push(Step {
        args: args.0,
        length,
        share: 0.5,
    });
    plan.leftovers.push(list_file.clone());
    plan.files.push((list_file, list));
    Ok(plan)
}

fn is_mp4(container: Container) -> bool {
    matches!(container, Container::Mp4 | Container::Mov)
}

/// Another file next to one
fn beside(to: &Path, what: &str) -> PathBuf {
    let name = to.file_name().unwrap_or_default();
    let mut name = name.to_owned();
    name.push(format!(".{what}"));
    to.with_file_name(name)
}

/// As a name of a file in a list for `ffmpeg`
fn quoted(path: &Path) -> Result<String, String> {
    let text = path.to_str().filter(|t| !t.contains(['\n', '\r']));
    let text = text.ok_or(tr!("This folder’s name contains unsupported characters."))?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

fn copy_sound(project: &Project, library: &Library, to: &Path) -> Result<Plan, String> {
    same_sound(project, library)?;
    let clip = &project.joined()[0];
    let codec = &library[&clip.path].audios[clip.track].codec;
    let (_, muxer) = file_of(codec).ok_or(tr!("No file format supports this audio."))?;
    let length = clip.to - clip.from;
    let mut args = Args::default();
    args.add(["-ss", &clip.from.decimal()]).file(&clip.path);
    args.add(["-t", &length.decimal()]);
    args.add(["-map", &format!("0:a:{}", clip.track), "-c", "copy"]);
    args.add(["-map_chapters", "-1", "-f", muxer]).add([to]);
    Ok(single(args, length))
}

fn single(args: Args, length: Time) -> Plan {
    let step = Step {
        args: args.0,
        length,
        share: 1.0,
    };
    Plan {
        steps: vec![step],
        ..Plan::default()
    }
}

/// Which pictures or samples belong to which clip: for each, how many it has. They are counted from the start of all,
/// so that nothing adds up.
pub fn counts(clips: &[Clip], rate: Rate) -> Vec<i64> {
    let mut end = Time::ZERO;
    let mut before = 0;
    let counts = clips.iter().map(|clip| {
        end = end + clip.length();
        let count = (rate.count(end) - before).max(1);
        before += count;
        count
    });
    counts.collect()
}

/// How many samples there are after each of the counts above, one after the other
pub fn samples(counts: &[i64], rate: Rate) -> Vec<i64> {
    let sample = Rate::new(SAMPLES, 1);
    let (mut pictures, mut before) = (0, 0);
    let samples = counts.iter().map(|count| {
        pictures += count;
        let end = sample.count(Time::of(pictures, rate));
        let new = end - before;
        before = end;
        new
    });
    samples.collect()
}

/// The inputs, and what is done to them
struct Graph {
    args: Args,
    inputs: usize,
    filters: Vec<String>,
    /// What comes out of it: `[v]`, `[a]`, or none
    has_picture: bool,
    has_sound: bool,
    length: Time,
}

impl Graph {
    fn input(&mut self) -> usize {
        self.inputs += 1;
        self.inputs - 1
    }

    /// `ffmpeg` makes this one by itself.
    fn made(&mut self, what: &str, length: Time) -> usize {
        let length = (length + MORE).decimal();
        self.args.add(["-f", "lavfi", "-t", &length, "-i", what]);
        self.input()
    }

    fn finish(mut self) -> (Args, Time) {
        self.args
            .add(["-filter_complex", &self.filters.join(";\n")]);
        if self.has_picture {
            self.args.add(["-map", "[v]"]);
        }
        if self.has_sound {
            self.args.add(["-map", "[a]"]);
        }
        // Where it was filmed, and what was in it before, isn't for everyone.
        self.args
            .add(["-map_metadata", "-1", "-map_chapters", "-1"]);
        (self.args, self.length)
    }
}

/// Everything in a row. Without a size, there is only sound.
fn graph(
    project: &Project,
    library: &Library,
    size: Option<(u32, u32)>,
    rate: Rate,
    abilities: &Abilities,
    args: Args,
) -> Result<Graph, String> {
    let clips = project.joined();
    let has_sound = project.has_sound(library);
    let pictures = counts(&clips, rate);
    let lengths = samples(&pictures, rate);
    let total: i64 = lengths.iter().sum();
    let mut graph = Graph {
        args,
        inputs: 0,
        filters: Vec::new(),
        has_picture: size.is_some(),
        has_sound,
        length: Time::of(pictures.iter().sum(), rate),
    };
    let mut parts = String::new();
    for (i, clip) in clips.iter().enumerate() {
        let media = library.get(&clip.path).ok_or_else(|| missing(&clip.path))?;
        // A bit earlier than that, as times in files are rounded, and a picture could be missed.
        let early = Time(media.least().0 / 4).min(clip.from);
        let from = (clip.from - early).decimal();
        let length = (clip.to - clip.from + early + MORE).decimal();
        graph
            .args
            .add(["-ss", &from, "-t", &length])
            .file(&clip.path);
        let input = graph.input();
        if let Some(size) = size {
            let end = pictures[i];
            let chain = match &media.video {
                Some(video) => {
                    let start = format!("[{input}:V:0]{}", timed(early, clip.speed));
                    picture(clip, video, (size, rate), end, abilities, start)
                }
                None => {
                    let (width, height) = size;
                    let color = format!("color=c=black:s={width}x{height}:r={}", rate.fraction());
                    let black = graph.made(&color, Time::of(end, rate));
                    format!("[{black}:v:0]setsar=1,format=yuv420p,{TAGS},trim=end_frame={end}")
                }
            };
            graph.filters.push(format!("{chain}[v{i}]"));
            parts += &format!("[v{i}]");
        }
        if has_sound {
            let is_heard = project.has_own_sound
                && !clip.is_mute
                && clip.volume > 0
                && clip.track < media.audios.len();
            let chain = match is_heard {
                true => {
                    let start = format!(
                        "[{input}:a:{}]asetpts=PTS-{}/TB",
                        clip.track,
                        early.decimal()
                    );
                    sound(clip, lengths[i], &start)
                }
                false => {
                    let time = Time::of(lengths[i], Rate::new(SAMPLES, 1));
                    let silence = graph.made(&format!("anullsrc=r={SAMPLES}:cl=stereo"), time);
                    format!("[{silence}:a:0]{SAME_SOUND},{}", exactly(lengths[i]))
                }
            };
            graph.filters.push(format!("{chain}[a{i}]"));
            parts += &format!("[a{i}]");
        }
    }
    let (v, a) = (u8::from(size.is_some()), u8::from(has_sound));
    let outputs = match (size.is_some(), has_sound) {
        (true, true) => "[vs][as]",
        (true, false) => "[vs]",
        (false, true) => "[as]",
        (false, false) => return Err(tr!("This project has no audio.").to_owned()),
    };
    graph.filters.push(format!(
        "{parts}concat=n={}:v={v}:a={a}{outputs}",
        clips.len()
    ));
    if size.is_some() {
        // It rounds times, but not so much that this wouldn't find the right place for each picture.
        let rate = rate.fraction();
        graph
            .filters
            .push(format!("[vs]fps={rate}:start_time=0[v]"));
    }
    if has_sound {
        match &project.sound {
            Some(added) => {
                graph.args.file(&added.path);
                let input = graph.input();
                graph.filters.push(format!(
                    "[{input}:a:0]{SAME_SOUND},volume={},{}[added]",
                    share(added.volume),
                    exactly(total)
                ));
                graph.filters.push(
                    "[as][added]amix=inputs=2:duration=first:normalize=0,asetpts=N/SR/TB[a]"
                        .to_owned(),
                );
            }
            None => graph.filters.push("[as]asetpts=N/SR/TB[a]".to_owned()),
        }
    }
    Ok(graph)
}

/// All sound has the same form. Gaps in it become silence, and it begins at 0.
const SAME_SOUND: &str = "aresample=48000:async=1:first_pts=0,\
                          aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo";

/// What the colors of the result mean
const TAGS: &str = "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";

/// Percent as a factor
fn share(percent: i64) -> String {
    format!("{}.{:02}", percent / 100, percent % 100)
}

fn timed(early: Time, speed: i64) -> String {
    format!("setpts=(PTS-{}/TB)*100/{speed}", early.decimal())
}

/// That many samples, and no less
fn exactly(samples: i64) -> String {
    format!("apad,atrim=end_sample={samples},asetpts=N/SR/TB")
}

/// What is done to the picture of a clip
fn picture(
    clip: &Clip,
    video: &Video,
    (size, rate): ((u32, u32), Rate),
    count: i64,
    abilities: &Abilities,
    start: String,
) -> String {
    let own = (f64::from(video.size.0), f64::from(video.size.1));
    let mut all = vec![start];
    if !video.is_square {
        all.push(format!("scale={}:{},setsar=1", video.size.0, video.size.1));
    }
    if let Some(crop) = clip.crop {
        let r = crop.rounded(own);
        all.push(format!("crop={}:{}:{}:{}:exact=1", r.w, r.h, r.x, r.y));
    }
    if clip.turn.is_mirrored {
        all.push("hflip".to_owned());
    }
    match clip.turn.quarters {
        1 => all.push("transpose=1".to_owned()),
        2 => all.push("hflip,vflip".to_owned()),
        3 => all.push("transpose=2".to_owned()),
        _ => {}
    }
    if video.is_hdr && abilities.has_tone_mapping() {
        all.push(
            "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,\
             tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv"
                .to_owned(),
        );
    }
    // The whole of it, with black around it if it has another shape
    let space = (f64::from(size.0), f64::from(size.1));
    let place = fit(clip.shown(own), space);
    let (width, height) = (even(place.w).max(2), even(place.h).max(2));
    all.push(format!(
        "scale={width}:{height}:flags=bicubic:out_color_matrix=bt709:out_range=tv"
    ));
    if (width, height) != size {
        let (left, top) = (size.0.saturating_sub(width), size.1.saturating_sub(height));
        // Whole pixels of the colors, which have half as many
        let (left, top) = (left / 4 * 2, top / 4 * 2);
        all.push(format!("pad={}:{}:{left}:{top}:black", size.0, size.1));
    }
    all.push(format!(
        "setsar=1,fps={}:start_time=0,format=yuv420p,{TAGS}",
        rate.fraction()
    ));
    // The last one stays if there are too few.
    all.push(format!(
        "tpad=stop=-1:stop_mode=clone,trim=end_frame={count},setpts=PTS-STARTPTS"
    ));
    all.extend(fades(clip, "fade"));
    all.join(",")
}

fn even(side: f64) -> u32 {
    ((side / 2.0).round() * 2.0).max(0.0) as u32
}

fn fades(clip: &Clip, filter: &str) -> Vec<String> {
    let mut all = Vec::new();
    if clip.fade_in > Time::ZERO {
        all.push(format!("{filter}=t=in:st=0:d={}", clip.fade_in.decimal()));
    }
    if clip.fade_out > Time::ZERO {
        let start = (clip.length() - clip.fade_out).decimal();
        all.push(format!(
            "{filter}=t=out:st={start}:d={}",
            clip.fade_out.decimal()
        ));
    }
    all
}

/// What is done to the sound of a clip
fn sound(clip: &Clip, samples: i64, start: &str) -> String {
    let mut all = vec![start.to_owned(), SAME_SOUND.to_owned()];
    all.extend(tempo(clip.speed));
    if clip.volume != 100 {
        all.push(format!("volume={}", share(clip.volume)));
    }
    all.push(exactly(samples));
    all.extend(fades(clip, "afade"));
    all.join(",")
}

/// Another speed, but as high or low as before. The filter does no more than half or twice as fast well.
fn tempo(speed: i64) -> Vec<String> {
    let mut rest = speed as f64 / 100.0;
    let mut all = Vec::new();
    while (rest - 1.0).abs() > 1e-9 {
        let step = rest.clamp(0.5, 2.0);
        all.push(format!("atempo={step}"));
        rest /= step;
    }
    all
}

fn need(encoder: &str, abilities: &Abilities) -> Result<(), String> {
    match abilities.has(encoder) {
        true => Ok(()),
        false => Err(format!(
            "{} {}",
            tr!(
                "This version of ffmpeg doesn’t include “{encoder}”.",
                encoder
            ),
            less()
        )),
    }
}

/// The encoder for a kind of sound, and how good it is
fn sound_args(
    kind: SoundKind,
    bits: i64,
    abilities: &Abilities,
    args: &mut Args,
) -> Result<(), String> {
    let encoder = kind.format().5;
    need(encoder, abilities)?;
    args.add(["-c:a", encoder]);
    if kind.has_loss() {
        args.add(["-b:a", &format!("{bits}k")]);
    }
    Ok(())
}

fn only_sound(
    project: &Project,
    library: &Library,
    options: &Options,
    (kind, abilities): (SoundKind, &Abilities),
    to: &Path,
) -> Result<Plan, String> {
    // Samples are counted instead of pictures.
    let rate = Rate::new(SAMPLES, 1);
    let graph = graph(project, library, None, rate, abilities, Args::default())?;
    let (mut args, length) = graph.finish();
    sound_args(kind, options.sound_bits, abilities, &mut args)?;
    args.add(["-f", kind.format().4]).add([to]);
    Ok(single(args, length))
}

fn gif(
    project: &Project,
    library: &Library,
    options: &Options,
    abilities: &Abilities,
    to: &Path,
) -> Result<Plan, String> {
    let (size, rate) = output(project, library, options);
    // It has at most 256 colors, which are the best ones for this video. Doing it in two runs doesn't need all pictures
    // in memory.
    let palette = beside(to, "palette");
    let mut silent = project.clone();
    silent.sound = None;
    silent.has_own_sound = false;
    let make = || {
        graph(
            &silent,
            library,
            Some(size),
            rate,
            abilities,
            Args::default(),
        )
    };
    let mut first = make()?;
    first
        .filters
        .push("[v]palettegen=stats_mode=diff[p]".to_owned());
    first.has_picture = false;
    let (mut args, length) = first.finish();
    args.add(["-map", "[p]", "-frames:v", "1", "-c:v", "png"]);
    args.add(["-f", "image2", "-update", "1"]).add([&palette]);
    let find = Step {
        args: args.0,
        length,
        share: 0.4,
    };
    let mut second = make()?;
    second.args.add(["-f", "png_pipe"]).file(&palette);
    let input = second.input();
    second.filters.push(format!(
        "[v][{input}:v:0]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[g]"
    ));
    second.has_picture = false;
    let (mut args, length) = second.finish();
    args.add(["-map", "[g]", "-loop", "0", "-f", "gif"])
        .add([to]);
    let make = Step {
        args: args.0,
        length,
        share: 0.6,
    };
    Ok(Plan {
        files: Vec::new(),
        steps: vec![find, make],
        leftovers: vec![palette],
    })
}

/// Bits per second for the picture so that the file has a size
fn bits_for(megabytes: i64, sound: i64, length: Time) -> Result<i64, String> {
    let all = megabytes as f64 * 8e6 * 0.98 / length.seconds().max(0.001);
    let bits = all - sound as f64 * 1000.0;
    match bits < 40_000.0 {
        true => Err(tr!(
            "{size} MB is too small for {length} of video.",
            size = megabytes,
            length = length.show_short()
        )),
        false => Ok(bits as i64),
    }
}

fn video(
    project: &Project,
    library: &Library,
    options: &Options,
    (encoder, abilities): (&str, &Abilities),
    to: &Path,
) -> Result<Plan, String> {
    need(encoder, abilities)?;
    let (size, rate) = output(project, library, options);
    let has_sound = project.has_sound(library);
    let sound_bits = if has_sound { options.sound_bits } else { 0 };
    let bits = options
        .megabytes
        .map(|m| bits_for(m, sound_bits, project.length()))
        .transpose()?;
    let log = beside(to, "log");
    let make = |pass: Option<u8>| -> Result<Step, String> {
        let mut args = Args::default();
        let is_vaapi = encoder.ends_with("_vaapi");
        if is_vaapi {
            args.add(["-vaapi_device", "/dev/dri/renderD128"]);
        }
        // The first of two runs only looks at the picture.
        let is_look = pass == Some(1);
        let mut project = project.clone();
        if is_look {
            project.sound = None;
            project.has_own_sound = false;
        }
        let mut graph = graph(&project, library, Some(size), rate, abilities, args)?;
        if is_vaapi {
            graph.filters.push("[v]format=nv12,hwupload[h]".to_owned());
            graph.has_picture = false;
        }
        let (mut args, length) = graph.finish();
        if is_vaapi {
            args.add(["-map", "[h]"]);
        }
        args.add(["-c:v", encoder]);
        args.add(encoder_args(encoder, options, bits, rate));
        if let Some(pass) = pass {
            args.add(["-pass", &pass.to_string(), "-passlogfile"]);
            args.add([&log]);
        }
        let share = match pass {
            Some(1) => 0.4,
            Some(_) => 0.6,
            None => 1.0,
        };
        if is_look {
            args.add(["-f", "null", "-"]);
            return Ok(Step {
                args: args.0,
                length,
                share,
            });
        }
        if has_sound {
            let kind = options.video_sound();
            sound_args(kind, options.sound_bits, abilities, &mut args)?;
        }
        if is_mp4(options.container) {
            args.add(["-movflags", "+faststart"]);
            if options.codec == Codec::Hevc {
                // Otherwise, nothing of Apple plays it.
                args.add(["-tag:v", "hvc1"]);
            }
        }
        args.add(["-f", options.container.muxer()]).add([to]);
        Ok(Step {
            args: args.0,
            length,
            share,
        })
    };
    if bits.is_some() && ["libx264", "libvpx-vp9"].contains(&encoder) {
        let log = beside(to, "log-0.log");
        return Ok(Plan {
            files: Vec::new(),
            steps: vec![make(Some(1))?, make(Some(2))?],
            leftovers: vec![beside(&log, "mbtree"), log],
        });
    }
    Ok(Plan {
        steps: vec![make(None)?],
        ..Plan::default()
    })
}

/// How good it gets, in the words of each encoder
fn encoder_args(encoder: &str, options: &Options, bits: Option<i64>, rate: Rate) -> Vec<String> {
    let crf = crf(options.quality);
    let quality = options.quality.clamp(0, 100) as f64;
    let number = |n: f64| format!("{n:.0}");
    let mut args: Vec<String> = Vec::new();
    let mut add = |words: &[&str]| args.extend(words.iter().map(|w| (*w).to_owned()));
    // It can be shown from any two seconds on.
    let gap = number((rate.value() * 2.0).clamp(1.0, 600.0));
    let wanted = bits.map(|b| b.to_string());
    match (encoder, &wanted) {
        ("libx264", None) => add(&["-preset", "medium", "-crf", &format!("{crf:.1}")]),
        ("libx264", Some(bits)) => add(&["-preset", "medium", "-b:v", bits]),
        ("libx265", None) => {
            // They mean almost the same picture.
            let crf = format!("{:.1}", crf + 4.0);
            add(&["-preset", "medium", "-crf", &crf]);
        }
        ("libx265", Some(bits)) => add(&["-preset", "medium", "-b:v", bits]),
        ("libsvtav1", None) => {
            add(&["-preset", "7", "-crf", &number(crf + 9.0)]);
        }
        ("libsvtav1", Some(bits)) => add(&["-preset", "7", "-b:v", bits]),
        ("libvpx-vp9" | "libaom-av1", None) => {
            add(&["-b:v", "0", "-crf", &number(crf + 9.0), "-row-mt", "1"]);
            add(&["-cpu-used", if encoder == "libaom-av1" { "6" } else { "2" }]);
        }
        ("libvpx-vp9" | "libaom-av1", Some(bits)) => {
            add(&["-b:v", bits, "-row-mt", "1"]);
            add(&["-cpu-used", if encoder == "libaom-av1" { "6" } else { "2" }]);
        }
        ("h264_videotoolbox" | "hevc_videotoolbox", _) => {
            // Text and lines need more than what the middle would be.
            add(&["-q:v", &number((25.0 + quality * 0.55).min(90.0))]);
        }
        (_, _) if encoder.ends_with("_nvenc") => {
            let quality = number(crf + 3.0);
            add(&["-preset", "p5", "-rc", "vbr", "-cq", &quality, "-b:v", "0"]);
        }
        (_, _) if encoder.ends_with("_vaapi") => {
            add(&["-rc_mode", "CQP", "-qp", &number(crf + 2.0)]);
        }
        (_, Some(bits)) => add(&["-b:v", bits]),
        (_, None) => {
            // This one only knows bits, as much as is needed for HD.
            let bits = 6e6 * 2_f64.powf((23.0 - crf) / 6.0);
            add(&["-b:v", &number(bits)]);
        }
    }
    add(&["-g", &gap]);
    args
}
