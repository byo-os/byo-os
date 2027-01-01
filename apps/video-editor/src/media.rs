//! What is in a file, as `ffprobe` says it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::time::{Rate, Time};
use byo_kit::tr;

#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub codec: String,
    /// As it is shown: turned as the file says, and with square pixels
    pub size: (u32, u32),
    pub rate: Rate,
    /// Its pixels are square already.
    pub is_square: bool,
    /// The file says that it has to be turned.
    pub is_turned: bool,
    /// It has brighter colors than ordinary screens.
    pub is_hdr: bool,
    /// What its times are counted in
    pub base: Rate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub codec: String,
    pub channels: u32,
    pub label: String,
    /// Bits per second, or 0 if nobody knows
    pub bits: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub path: PathBuf,
    pub length: Time,
    /// What the file calls the time at which it begins. For us, that is always 0.
    pub start: Time,
    pub bytes: u64,
    /// Such as `mov,mp4,m4a,3gp,3g2,mj2`
    pub format: String,
    pub video: Option<Video>,
    pub audios: Vec<Audio>,
    /// Where it can be cut without encoding it again, once that is known
    pub keys: Vec<Time>,
}

/// All files that a project is about
pub type Library = HashMap<PathBuf, Media>;

/// For `ffprobe`, without the file
pub const PROBE: [&str; 6] = [
    "-v",
    "error",
    "-of",
    "json",
    "-show_format",
    "-show_streams",
];

impl Media {
    /// Read what `ffprobe -of json -show_format -show_streams` writes.
    pub fn parse(path: &Path, json: &str) -> Result<Self, String> {
        let all: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let streams = all["streams"].as_array().map_or(&[][..], Vec::as_slice);
        let of_kind = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
        // Pictures of an album aren't a video.
        let is_cover = |s: &&Value| {
            s["disposition"]["attached_pic"] == 1 || s["disposition"]["timed_thumbnails"] == 1
        };
        let video = of_kind("video").find(|s| !is_cover(s)).and_then(video);
        let audios: Vec<_> = of_kind("audio").enumerate().map(audio).collect();
        if video.is_none() && audios.is_empty() {
            return Err(tr!("This file has no video or audio.").to_owned());
        }
        let format = &all["format"];
        let time = |v: &Value| v.as_str().and_then(Time::parse);
        let longest = streams.iter().filter_map(|s| time(&s["duration"])).max();
        let length = time(&format["duration"]).or(longest);
        let length = length.filter(|l| *l > Time::ZERO).ok_or(tr!(
            "Its duration is unknown. The file may be incomplete or still recording."
        ))?;
        Ok(Self {
            path: path.to_owned(),
            length,
            start: time(&format["start_time"]).unwrap_or_default(),
            bytes: number(&format["size"]).unwrap_or(0),
            format: text(&format["format_name"]).to_owned(),
            video,
            audios,
            keys: Vec::new(),
        })
    }

    /// The size of its picture, if it has one
    pub fn size(&self) -> Option<(f64, f64)> {
        let (width, height) = self.video.as_ref()?.size;
        Some((width.into(), height.into()))
    }

    /// The closest moment at which a picture begins
    pub fn snap(&self, time: Time) -> Time {
        match &self.video {
            Some(video) => video.rate.snap(time),
            None => time,
        }
    }

    /// The least that can be left of it
    pub fn least(&self) -> Time {
        match &self.video {
            Some(video) => video.rate.length(),
            None => Time::from_seconds(0.02),
        }
    }

    /// Bits per second of all that is in it
    pub fn bits(&self) -> f64 {
        self.bytes as f64 * 8.0 / self.length.seconds().max(0.001)
    }
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Some numbers are texts there.
fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn video(stream: &Value) -> Option<Video> {
    let side = |name: &str| number(&stream[name]).and_then(|n| u32::try_from(n).ok());
    let (width, height) = (side("width")?, side("height")?);
    if width == 0 || height == 0 || width > 32_768 || height > 32_768 {
        return None;
    }
    let shape = text(&stream["sample_aspect_ratio"]).replace(':', "/");
    let shape = Rate::parse(&shape).filter(|s| (0.1..10.0).contains(&s.value()));
    let shape = shape.map_or(1.0, Rate::value);
    let is_square = (shape - 1.0).abs() < 0.001;
    let shown = match is_square {
        true => width,
        false => (f64::from(width) * shape).round() as u32,
    };
    let sides = stream["side_data_list"].as_array();
    let angle = sides
        .into_iter()
        .flatten()
        .find_map(|s| s["rotation"].as_f64());
    let angle = angle.or_else(|| text(&stream["tags"]["rotate"]).parse().ok());
    let quarters = (angle.unwrap_or(0.0) / 90.0).round() as i64;
    let size = match quarters % 2 {
        0 => (shown, height),
        _ => (height, shown),
    };
    // The average is right if they don't all take the same time.
    let rates = ["avg_frame_rate", "r_frame_rate"].into_iter();
    let mut rates = rates.filter_map(|name| Rate::parse(text(&stream[name])));
    let rate = rates.find(|r| (1.0..=480.0).contains(&r.value()));
    Some(Video {
        codec: text(&stream["codec_name"]).to_owned(),
        size,
        rate: rate.unwrap_or(Rate::new(30, 1)).usual(),
        is_square,
        is_turned: quarters % 4 != 0,
        is_hdr: ["arib-std-b67", "smpte2084"].contains(&text(&stream["color_transfer"])),
        base: Rate::parse(text(&stream["time_base"])).unwrap_or(Rate::new(1, 1000)),
    })
}

fn audio((i, stream): (usize, &Value)) -> Audio {
    let tags = &stream["tags"];
    let (title, language) = (text(&tags["title"]), text(&tags["language"]));
    let language = Some(language).filter(|l| !l.is_empty() && *l != "und");
    let language = language.map_or(String::new(), byo_kit::language::shown);
    let label = match (title.is_empty(), language.is_empty()) {
        (true, true) => tr!("Track {number}", number = i + 1),
        (true, false) => format!("{} ({language})", tr!("Track {number}", number = i + 1)),
        (false, true) => title.to_owned(),
        (false, false) => format!("{title} ({language})"),
    };
    Audio {
        codec: text(&stream["codec_name"]).to_owned(),
        channels: number(&stream["channels"]).map_or(2, |c| c.min(64) as u32),
        label: label.replace(char::is_control, " "),
        bits: number(&stream["bit_rate"]).unwrap_or(0),
    }
}

/// Which pictures don't need any other, from what `ffprobe -show_entries packet=pts,flags -of csv=p=0` writes
pub fn parse_keys(lines: &str, media: &Media) -> Vec<Time> {
    let Some(video) = &media.video else {
        return Vec::new();
    };
    let keys = lines.lines().filter_map(|line| {
        let (time, flags) = line.split_once(',')?;
        let time = time.parse().ok().filter(|_| flags.starts_with('K'))?;
        // It is counted in units, of which there are so many in a second.
        let units = Rate::new(video.base.den, video.base.num);
        Some((Time::of(time, units) - media.start).max(Time::ZERO))
    });
    let mut keys: Vec<_> = keys.collect();
    keys.sort();
    keys.dedup();
    keys
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A video of some seconds, with a key frame in each second
    pub fn made(name: &str, seconds: i64, size: (u32, u32), rate: Rate) -> Media {
        let second = |n: i64| Time::from_seconds(n as f64);
        Media {
            path: format!("/v/{name}").into(),
            length: second(seconds),
            start: Time::ZERO,
            bytes: 1_000_000 * seconds as u64,
            format: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            video: Some(Video {
                codec: "h264".into(),
                size,
                rate,
                is_square: true,
                is_turned: false,
                is_hdr: false,
                base: Rate::new(1, 90_000),
            }),
            audios: vec![Audio {
                codec: "aac".into(),
                channels: 2,
                label: "Track 1".into(),
                bits: 128_000,
            }],
            keys: (0..seconds).map(second).collect(),
        }
    }

    pub fn sound(name: &str, seconds: i64) -> Media {
        Media {
            video: None,
            format: "mp3".into(),
            keys: Vec::new(),
            ..made(name, seconds, (2, 2), Rate::new(25, 1))
        }
    }

    const PHONE: &str = r#"{"streams": [
        {"codec_type": "video", "codec_name": "mjpeg", "width": 10, "height": 10,
         "disposition": {"attached_pic": 1}},
        {"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080,
         "avg_frame_rate": "71880/2399", "r_frame_rate": "30/1", "time_base": "1/600",
         "color_transfer": "arib-std-b67", "disposition": {"attached_pic": 0},
         "side_data_list": [{"side_data_type": "DOVI"}, {"rotation": -90}]},
        {"codec_type": "audio", "codec_name": "aac", "channels": 1, "bit_rate": "96000",
         "tags": {"language": "und"}},
        {"codec_type": "audio", "codec_name": "aac", "channels": 6,
         "tags": {"language": "de", "title": "Director\n"}},
        {"codec_type": "data"}],
        "format": {"duration": "10.500000", "start_time": "0.500000", "size": "1234",
         "format_name": "mov,mp4"}}"#;

    #[test]
    fn a_video_of_a_phone() {
        let media = Media::parse(Path::new("/a/b.mov"), PHONE).unwrap();
        let video = media.video.clone().unwrap();
        assert_eq!(video.codec, "hevc");
        assert_eq!(video.size, (1080, 1920));
        assert_eq!(video.rate, Rate::new(30_000, 1001));
        assert!(video.is_hdr && video.is_turned && video.is_square);
        assert_eq!(media.length, Time::from_seconds(10.5));
        assert_eq!(media.bytes, 1234);
        assert_eq!(name_of(&media.path), "b.mov");
        let labels: Vec<_> = media.audios.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Track 1", "Director  (German)"]);
        let keys = parse_keys("300,K__\n320,___\n900,K_\nN/A,K__\nx\n", &media);
        assert_eq!(keys, [Time::ZERO, Time::from_seconds(1.0)]);
    }

    #[test]
    fn pixels_that_are_not_square() {
        let json = r#"{"streams": [{"codec_type": "video", "width": 720, "height": 576,
            "sample_aspect_ratio": "16:11", "avg_frame_rate": "0/0", "r_frame_rate": "25/1"}],
            "format": {"duration": "1"}}"#;
        let media = Media::parse(Path::new("/a"), json).unwrap();
        let video = media.video.unwrap();
        assert_eq!((video.size, video.is_square), ((1047, 576), false));
        assert_eq!(video.rate, Rate::new(25, 1));
    }

    #[test]
    fn what_is_not_a_video() {
        let parse = |json| Media::parse(Path::new("/a"), json);
        assert!(parse("").is_err());
        assert!(parse("[]").is_err());
        assert!(parse(r#"{"streams": []}"#).is_err());
        let endless = r#"{"streams": [{"codec_type": "audio"}], "format": {}}"#;
        assert!(parse(endless).unwrap_err().contains("duration"));
        let huge = r#"{"streams": [{"codec_type": "video", "width": 99999999999, "height": 1}],
            "format": {"duration": "1"}}"#;
        assert!(parse(huge).is_err());
    }
}
