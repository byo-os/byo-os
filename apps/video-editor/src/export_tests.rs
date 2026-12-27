use std::path::{Path, PathBuf};

use crate::export::*;
use crate::geometry::{Rect, Turn};
use crate::media::Library;
use crate::media::tests::{made, sound};
use crate::project::tests::{library, two};
use crate::project::{Clip, End, Project, Sound};
use crate::time::{Rate, Time};
use crate::tools::{self, Abilities, Control};

fn seconds(s: f64) -> Time {
    Time::from_seconds(s)
}

fn abilities(encoders: &[&str]) -> Abilities {
    Abilities {
        encoders: encoders.iter().map(|e| (*e).to_owned()).collect(),
        filters: Default::default(),
    }
}

const USUAL: [&str; 6] = [
    "libx264",
    "libx265",
    "aac",
    "h264_nvenc",
    "libmp3lame",
    "libopus",
];

fn good() -> Options {
    Options::of(Preset::Good, true)
}

fn args(step: &Step) -> Vec<String> {
    let args = step.args.iter();
    args.map(|a| a.to_string_lossy().into_owned()).collect()
}

/// What comes after an argument
fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    let at = args.iter().position(|a| a == name);
    at.map_or("", |at| &args[at + 1])
}

fn plan_for(p: &Project, library: &Library, options: &Options) -> Result<Plan, String> {
    let to = Path::new("/out/.x.part");
    plan(p, library, options, "libx264", &abilities(&USUAL), to)
}

#[test]
fn pictures_and_samples_do_not_add_up_to_something_else() {
    // Each is a bit more than three pictures long.
    let clips: Vec<_> = (0..1000)
        .map(|i| Clip::new(i, Path::new("/a"), seconds(0.1234)))
        .collect();
    let rate = Rate::new(30_000, 1001);
    let pictures = counts(&clips, rate);
    let total: i64 = pictures.iter().sum();
    let length: Time = clips.iter().fold(Time::ZERO, |l, c| l + c.length());
    assert_eq!(total, rate.count(length));
    assert!(pictures.iter().all(|c| [3, 4].contains(c)));
    let samples = samples(&pictures, rate);
    let end = Time::of(total, rate).seconds() * 48_000.0;
    assert!((samples.iter().sum::<i64>() as f64 - end).abs() <= 0.5);
    // Not even in the middle
    let (mut p, mut s) = (0, 0);
    for (count, sample) in pictures.iter().zip(&samples) {
        (p, s) = (p + count, s + sample);
        let off = Time::of(p, rate).seconds() - s as f64 / 48_000.0;
        assert!(off.abs() < 0.000_011, "{off}");
    }
}

#[test]
fn what_is_done_to_each_clip() {
    let (mut p, library) = two();
    p.clips[0].crop = Some(Rect::new(100.0, 0.0, 600.0, 1080.0));
    p.clips[0].turn = Turn::default().right();
    p.clips[1].volume = 50;
    p.set_speed(2, 200);
    p.set_fade(2, End::End, seconds(1.0));
    let plan = plan_for(&p, &library, &good()).unwrap();
    let args = args(&plan.steps[0]);
    let graph = after(&args, "-filter_complex");
    for part in [
        "[0:V:0]setpts=(PTS-0.000000/TB)*100/100,crop=600:1080:100:0:exact=1,transpose=1,",
        "scale=1080:600:",
        "fps=30:start_time=0,",
        "trim=end_frame=300,",
        // A square in the middle of it
        "scale=600:600:flags=bicubic:out_color_matrix=bt709:out_range=tv,pad=1080:600:240:0:black",
        "trim=end_frame=75,",
        "fade=t=out:st=1.500000:d=1.000000",
        "atempo=2,volume=0.50,apad,atrim=end_sample=120000",
        "[v0][a0][v1][a1]concat=n=2:v=1:a=1[vs][as]",
    ] {
        assert!(graph.contains(part), "{part} in {graph}");
    }
    assert_eq!(after(&args, "-c:v"), "libx264");
    assert_eq!(after(&args, "-f"), "mp4");
    assert_eq!(args.last().unwrap(), "/out/.x.part");
    assert_eq!(plan.steps[0].length, seconds(12.5));
    // Nothing of where it was filmed
    assert_eq!(after(&args, "-map_metadata"), "-1");
}

#[test]
fn a_bit_earlier_so_that_no_picture_is_missed() {
    let (mut p, library) = two();
    p.split(seconds(5.0), &library);
    p.remove(1);
    let plan = plan_for(&p, &library, &good()).unwrap();
    let args = args(&plan.steps[0]);
    assert_eq!(after(&args, "-ss"), "4.990000");
    assert!(after(&args, "-filter_complex").contains("PTS-0.010000/TB"));
    // Names can be anything, but they are always whole paths.
    assert_eq!(after(&args, "-i"), "/v/a.mp4");
}

#[test]
fn sound_of_others() {
    let (mut p, mut library) = two();
    let song = sound("song.mp3", 60);
    p.sound = Some(Sound {
        path: song.path.clone(),
        volume: 30,
    });
    assert!(
        plan_for(&p, &library, &good())
            .unwrap_err()
            .contains("song.mp3")
    );
    library.insert(song.path.clone(), song);
    p.has_own_sound = false;
    let plan = plan_for(&p, &library, &good()).unwrap();
    let graph = after(&args(&plan.steps[0]), "-filter_complex").to_owned();
    assert_eq!(graph.matches("anullsrc").count(), 0, "they are inputs");
    assert!(
        graph.contains("volume=0.30,apad,atrim=end_sample=720000"),
        "{graph}"
    );
    assert!(graph.contains("amix=inputs=2"), "{graph}");
    // No sound at all
    p.sound = None;
    let plan = plan_for(&p, &library, &good()).unwrap();
    let args = args(&plan.steps[0]);
    assert!(after(&args, "-filter_complex").contains("concat=n=2:v=1:a=0[vs]"));
    assert!(!args.contains(&"[a]".to_owned()) && !args.contains(&"-c:a".to_owned()));
    let sound = Options::of(Preset::Sound, false);
    assert!(plan_for(&p, &library, &sound).is_err());
}

#[test]
fn speeds_of_sound() {
    let factors = |speed| {
        let (mut p, library) = two();
        p.remove(2);
        p.set_speed(1, speed);
        let plan = plan_for(&p, &library, &good()).unwrap();
        let args = args(&plan.steps[0]);
        let graph = after(&args, "-filter_complex");
        let found = graph.split(',').filter_map(|f| f.strip_prefix("atempo="));
        found.map(|f| f.parse::<f64>().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(factors(100), [0.0; 0]);
    assert_eq!(factors(25), [0.5, 0.5]);
    assert_eq!(factors(400), [2.0, 2.0]);
    assert_eq!(factors(125), [1.25]);
    assert!((factors(300).iter().product::<f64>() - 3.0).abs() < 1e-9);
}

#[test]
fn how_large_the_picture_is() {
    let (p, library) = two();
    let size = |preset| output(&p, &library, &Options::of(preset, true));
    assert_eq!(size(Preset::Good), ((1920, 1080), Rate::new(30, 1)));
    assert_eq!(size(Preset::Small), ((1280, 720), Rate::new(30, 1)));
    assert_eq!(size(Preset::Gif), ((640, 360), Rate::new(12, 1)));
    let large = Options {
        side: Some(2160),
        rate: Some(Rate::new(60, 1)),
        ..good()
    };
    // Nothing is made larger, as it wouldn't get better.
    assert_eq!(output(&p, &library, &large), size(Preset::Good));
}

#[test]
fn how_large_the_file_is() {
    let (p, library) = two();
    let size = |options: &Options| estimate(&p, &library, options);
    let web = Options::of(Preset::Web, true);
    let small = Options::of(Preset::Small, true);
    // 15 seconds in HD
    assert!((2e6..14e6).contains(&size(&web)), "{}", size(&web));
    assert!(size(&small) < size(&web) && size(&web) < size(&good()));
    let copy = size(&Options::of(Preset::Copy, true));
    assert!((14.9e6..15.5e6).contains(&copy), "{copy}");
    let exact = Options {
        megabytes: Some(8),
        ..web
    };
    assert_eq!(size(&exact), 8e6);
    let sound = size(&Options::of(Preset::Sound, true));
    assert!((3e5..4e5).contains(&sound), "{sound}");
}

#[test]
fn two_runs_for_an_exact_size() {
    let (p, library) = two();
    let mut options = Options {
        megabytes: Some(10),
        ..good()
    };
    let plan = plan_for(&p, &library, &options).unwrap();
    assert_eq!(plan.steps.len(), 2);
    let first = args(&plan.steps[0]);
    assert_eq!(
        (after(&first, "-pass"), first.last().unwrap().as_str()),
        ("1", "-")
    );
    let second = args(&plan.steps[1]);
    let bits: f64 = after(&second, "-b:v").parse().unwrap();
    assert!((bits * 15.0 / 8.0 + 192_000.0 * 15.0 / 8.0) < 10e6);
    let log = PathBuf::from("/out/.x.part.log-0.log");
    assert!(plan.leftovers.contains(&log));
    options.megabytes = Some(0);
    assert!(plan_for(&p, &library, &options).is_err());
    // Hardware can't do that.
    options.megabytes = Some(10);
    assert_eq!(options.encoders(&abilities(&USUAL)), ["libx264"]);
}

#[test]
fn hardware_is_tried_first() {
    let all = abilities(&USUAL);
    assert_eq!(good().encoders(&all), ["h264_nvenc", "libx264"]);
    let slow = Options::of(Preset::Good, false);
    assert_eq!(slow.encoders(&all), ["libx264"]);
    assert!(is_hardware("hevc_videotoolbox") && !is_hardware("libx264"));
    let (p, library) = two();
    let to = Path::new("/out/x");
    let plan = plan(&p, &library, &good(), "h264_nvenc", &all, to).unwrap();
    assert_eq!(after(&args(&plan.steps[0]), "-rc"), "vbr");
}

#[test]
fn what_does_not_fit_together() {
    let mut options = Options {
        container: Container::Webm,
        ..good()
    };
    options.repair(&abilities(&USUAL));
    assert_eq!(options.container, Container::Mp4);
    options.codec = Codec::Vp9;
    options.repair(&abilities(&["libvpx-vp9"]));
    assert_eq!(options.container, Container::Webm);
    options.repair(&abilities(&USUAL));
    assert_eq!(
        (options.codec, options.container),
        (Codec::H264, Container::Mp4)
    );
    let (p, library) = two();
    let to = Path::new("/out/x");
    let error = plan(&p, &library, &options, "libx264", &abilities(&[]), to);
    assert!(error.unwrap_err().contains("libx264"));
}

#[test]
fn names_in_settings() {
    for (preset, name, _) in PRESETS {
        assert_eq!(Preset::from_name(name), Some(preset));
        assert_eq!(preset.name(), name);
    }
    for (kind, name, ..) in SOUNDS {
        assert_eq!(SoundKind::from_name(name), Some(kind));
        assert_eq!(kind.name(), name);
    }
    for (codec, name, _) in CODECS {
        assert_eq!(Codec::from_name(name), Some(codec));
        assert!(CONTAINERS.iter().any(|(c, ..)| c.can_have(codec)));
    }
    assert_eq!(Preset::from_name("x"), None);
}

#[test]
fn without_encoding() {
    let (mut p, library) = two();
    let copy = Options::of(Preset::Copy, true);
    assert!(
        copied(&p, &library)
            .unwrap_err()
            .contains("different files")
    );
    p.remove(2);
    p.trim(1, End::Start, seconds(3.0), &library);
    let all = copied(&p, &library).unwrap();
    assert!(note(&all).starts_with("All cuts"));
    let plan = plan_for(&p, &library, &copy).unwrap();
    let one = args(&plan.steps[0]);
    assert_eq!(
        (after(&one, "-ss"), after(&one, "-c")),
        ("3.000500", "copy")
    );
    assert_eq!(after(&one, "-t"), "6.999500");
    assert_eq!(ending(&p, &library, &copy), "mp4");

    p.trim(1, End::Start, seconds(3.4), &library);
    let all = copied(&p, &library).unwrap();
    assert_eq!(all[0].from, seconds(3.0));
    let text = note(&all);
    assert!(
        text.contains("0.4 s earlier, at 0:03.00 instead of 0:03.40"),
        "{text}"
    );

    // Without the middle
    let second = p.split(seconds(2.0), &library).unwrap();
    p.trim(second, End::Start, seconds(8.0), &library);
    let plan = plan_for(&p, &library, &copy).unwrap();
    assert_eq!(plan.steps.len(), 3);
    assert_eq!(
        plan.files[0].1,
        "ffconcat version 1.0\nfile '/out/.x.part.0'\nfile '/out/.x.part.1'\n"
    );
    assert_eq!(plan.leftovers.len(), 3);
    let shares: f64 = plan.steps.iter().map(|s| s.share).sum();
    assert!((shares - 1.0).abs() < 1e-9);

    // The sound can be left out without encoding.
    p.has_own_sound = false;
    let plan = plan_for(&p, &library, &copy).unwrap();
    assert!(!args(&plan.steps[0]).contains(&"0:a:0".to_owned()));

    p.clips[0].volume = 50;
    assert!(copied(&p, &library).unwrap_err().contains("volume"));
}

#[test]
fn sound_as_it_is() {
    let (mut p, library) = two();
    let options = Options {
        sound: SoundKind::Same,
        ..Options::of(Preset::Sound, true)
    };
    assert!(same_sound(&p, &library).is_err());
    p.remove(2);
    // A crop doesn't matter for that.
    p.clips[0].crop = Some(Rect::new(0.0, 0.0, 100.0, 100.0));
    assert_eq!(same_sound(&p, &library), Ok(()));
    assert_eq!(ending(&p, &library, &options), "m4a");
    let plan = plan_for(&p, &library, &options).unwrap();
    let args = args(&plan.steps[0]);
    assert_eq!(
        (after(&args, "-map"), after(&args, "-f")),
        ("0:a:0", "ipod")
    );
    p.set_speed(1, 200);
    assert!(same_sound(&p, &library).is_err());
}

#[test]
fn too_much_at_once() {
    let a = made("a.mp4", 600, (640, 360), Rate::new(25, 1));
    let mut p = Project::default();
    for _ in 0..201 {
        p.insert(0, &a.path, a.length);
    }
    let library = library(vec![a]);
    assert!(plan_for(&p, &library, &good()).unwrap_err().contains("200"));
}

// -- With the real program ----------------------------------------------------------------------

/// Makes a file, and says what is in it. Nothing if there is no `ffmpeg`, or not a usual one.
struct Real {
    folder: PathBuf,
    abilities: Abilities,
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Real {
    fn new(name: &str) -> Option<Self> {
        let abilities = Abilities::find().ok()?;
        if !["libx264", "aac"].iter().all(|e| abilities.has(e)) {
            return None;
        }
        // These are characters that mean something to `ffmpeg` or a shell.
        let name = format!("byo-video-{name}-{} it's 100%d; [a]", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).ok()?;
        Some(Self { folder, abilities })
    }

    fn run(&self, args: Vec<std::ffi::OsString>) {
        let result = tools::run(&args, &Control::default(), &mut |_| ());
        assert_eq!(result, Ok(()), "{args:?}");
    }

    /// A picture that moves, and a tone
    fn make(&self, name: &str, size: &str, rate: &str, samples: &str) -> crate::media::Media {
        let path = self.folder.join(name);
        let picture = format!("testsrc=s={size}:r={rate}:d=4");
        let tone = format!("sine=440:r={samples}:d=4");
        let words = [
            "-f",
            "lavfi",
            "-i",
            &picture,
            "-f",
            "lavfi",
            "-i",
            &tone,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "25",
            "-c:a",
            "aac",
        ];
        let mut args: Vec<_> = words.iter().map(std::ffi::OsString::from).collect();
        args.push(path.clone().into());
        self.run(args);
        let mut media = tools::probe(&path).unwrap();
        media.keys = tools::keys(&media).unwrap();
        media
    }

    fn export(&self, p: &Project, library: &Library, options: &Options) -> crate::media::Media {
        let end = ending(p, library, options);
        let to = self.folder.join(format!("result.{end}"));
        let plan = plan(p, library, options, "libx264", &self.abilities, &to).unwrap();
        for (path, content) in &plan.files {
            std::fs::write(path, content).unwrap();
        }
        plan.steps.into_iter().for_each(|step| self.run(step.args));
        tools::probe(&to).unwrap()
    }
}

#[test]
fn real_files() {
    let Some(real) = Real::new("files") else {
        eprintln!("there is no usual ffmpeg, so this is skipped");
        return;
    };
    let a = real.make("a.mp4", "160x90", "30000/1001", "44100");
    let b = real.make("b.mkv", "120x120", "25", "22050");
    assert_eq!(a.video.as_ref().unwrap().rate, Rate::new(30_000, 1001));
    let mut p = Project::default();
    p.insert(0, &a.path, a.length);
    p.insert(1, &b.path, b.length);
    let library = library(vec![a, b]);
    p.trim(1, End::Start, seconds(1.0), &library);
    p.split(seconds(2.0), &library);
    p.move_to(2, 0);
    p.set_speed(2, 200);
    p.set_fade(2, End::Start, seconds(0.5));
    p.clips[1].turn = Turn::default().mirrored();
    p.clips[2].volume = 20;
    p.sound = Some(Sound {
        path: p.clips[0].path.clone(),
        volume: 50,
    });
    let small = Options {
        quality: 10,
        ..Options::of(Preset::Good, false)
    };
    let result = real.export(&p, &library, &small);
    let video = result.video.clone().unwrap();
    assert_eq!(
        (video.size, video.rate),
        ((120, 120), Rate::new(30_000, 1001))
    );
    let off = (result.length - p.length()).seconds().abs();
    assert!(off < 0.05, "{off}");

    // The rest of what can be made
    let gif = real.export(&p, &library, &Options::of(Preset::Gif, false));
    assert!(gif.audios.is_empty() && gif.video.is_some());
    let wav = Options {
        sound: SoundKind::Wav,
        ..Options::of(Preset::Sound, false)
    };
    let wav = real.export(&p, &library, &wav);
    assert!((wav.length - p.length()).seconds().abs() < 0.001);
    let exact = Options {
        megabytes: Some(1),
        ..small
    };
    assert!(real.export(&p, &library, &exact).bytes < 1_100_000);
}

#[test]
fn real_copies() {
    let Some(real) = Real::new("copies") else {
        return;
    };
    for name in ["a.mp4", "a.mkv"] {
        let a = real.make(name, "160x90", "25", "48000");
        assert_eq!(a.keys.len(), 4, "{name}");
        let mut p = Project::default();
        p.insert(0, &a.path, a.length);
        let library = library(vec![a]);
        p.trim(1, End::Start, seconds(1.4), &library);
        p.trim(1, End::End, seconds(3.0), &library);
        let copy = Options::of(Preset::Copy, false);
        let one = real.export(&p, &library, &copy);
        // From the key frame at one second to the end at three
        assert!((one.length.seconds() - 2.0).abs() < 0.2, "{:?}", one.length);
        let second = p.split(seconds(0.6), &library).unwrap();
        p.move_to(second, 0);
        let two = real.export(&p, &library, &copy);
        assert!((two.length.seconds() - 2.0).abs() < 0.4, "{:?}", two.length);
        let same = Options {
            sound: SoundKind::Same,
            ..Options::of(Preset::Sound, false)
        };
        p.remove(second);
        assert!(real.export(&p, &library, &same).video.is_none());
    }
}

#[test]
fn stopping_it() {
    let Some(real) = Real::new("stop") else {
        return;
    };
    let words = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=s=640x360:r=60:d=3600",
        "-f",
        "null",
        "-",
    ];
    let args: Vec<_> = words.iter().map(std::ffi::OsString::from).collect();
    let control = Control::default();
    let result = tools::run(&args, &control, &mut |_| control.cancel());
    assert_eq!(result, Err(tools::Failure::Cancelled));
    let args: Vec<_> = ["-i", "/nothing here", "-f", "null", "-"]
        .iter()
        .map(std::ffi::OsString::from)
        .collect();
    let result = real_error(&args);
    assert!(result.contains("ffmpeg reported"), "{result}");
    drop(real);
}

fn real_error(args: &[std::ffi::OsString]) -> String {
    match tools::run(args, &Control::default(), &mut |_| ()) {
        Err(tools::Failure::Error(e)) => e,
        other => format!("{other:?}"),
    }
}
