//! Videos with the program `ffmpeg`, which people may have installed. Each run is a process of its own, so nothing that it does
//! wrong can hurt us, and one that hangs is simply ended.
//!
//! Whatever a decoder gets comes from someone else. So it only reads from its pipe, has none of our environment, can't write
//! files, always takes what comes for H.264, and always gives pictures of the size that we have asked for.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use byo_kit::{component, files, folders, programs};

use crate::codec::{Codec, Coder, Output, Setup};
use crate::flv::Flv;
use crate::yuv::nv12_length;

/// How long a process may take to end by itself
const ENDING: Duration = Duration::from_millis(200);

/// How long one may take to encode a few pictures while we try what works
const TRYING: Duration = Duration::from_secs(2);

/// What worked before is tried again after that, as there may be another driver.
const REMEMBERED: Duration = Duration::from_secs(30 * 24 * 3600);

/// Pictures that wait for the encoder
const MOST_RAW: usize = 3;
/// What waits for the decoder, which is small, but can come all at once
const MOST_CODED: usize = 128;
/// Decoded ones that nobody has taken yet
const MOST_DECODED: usize = 4;

/// More would only make us wait for each other.
#[cfg(target_os = "linux")]
const PIPE: libc::c_int = 1 << 20;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How to encode, best first
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    VideoToolbox,
    Nvenc,
    Vaapi,
    X264,
    OpenH264,
}

const WAYS: [Way; 5] = [
    Way::VideoToolbox,
    Way::Nvenc,
    Way::Vaapi,
    Way::X264,
    Way::OpenH264,
];

const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

impl Way {
    /// As `ffmpeg` calls it
    fn name(self) -> &'static str {
        match self {
            Self::VideoToolbox => "h264_videotoolbox",
            Self::Nvenc => "h264_nvenc",
            Self::Vaapi => "h264_vaapi",
            Self::X264 => "libx264",
            Self::OpenH264 => "libopenh264",
        }
    }

    /// What is special for each
    fn options(self) -> &'static str {
        match self {
            // Without `low_delay`, it holds back many pictures.
            Self::VideoToolbox => "-flags +low_delay -realtime 1 -prio_speed 1 -bf 0",
            Self::Nvenc => "-preset p1 -tune ull -zerolatency 1 -delay 0 -rc cbr -bf 0",
            Self::Vaapi => "-async_depth 1 -bf 0",
            Self::X264 => {
                "-preset veryfast -tune zerolatency -profile:v main -bf 0 -sc_threshold 0"
            }
            Self::OpenH264 => "-rc_mode bitrate -allow_skip_frames 0",
        }
    }
}

const QUIET: &str = "-hide_banner -loglevel error -nostdin -protocol_whitelist pipe";

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split_whitespace().map(str::to_owned)
}

fn encoder_arguments(way: Way, setup: &Setup) -> Vec<String> {
    let Setup {
        width,
        height,
        rate,
        bits,
        ..
    } = *setup;
    let mut all: Vec<String> = words(QUIET).collect();
    if way == Way::Vaapi {
        all.extend(["-vaapi_device".into(), VAAPI_DEVICE.into()]);
    }
    all.extend(words("-f rawvideo -pix_fmt bgr0 -video_size"));
    all.push(format!("{width}x{height}"));
    all.extend(["-framerate".into(), rate.to_string()]);
    all.extend(words("-i pipe:0 -vf"));
    let size = match setup.is_half {
        true => {
            let half = |side: usize| (side / 2).next_multiple_of(2);
            format!("{}:{}:", half(width), half(height))
        }
        false => String::new(),
    };
    let format = match way {
        Way::Vaapi => "nv12,hwupload",
        _ => "yuv420p",
    };
    // Both sides have to mean the same colors.
    all.push(format!(
        "scale={size}out_color_matrix=bt709:out_range=tv:flags=area,format={format}"
    ));
    all.extend(words(
        "-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv -c:v",
    ));
    all.push(way.name().into());
    all.extend(words(way.options()));
    // Only the first picture is a whole one. If someone needs another, there is a new process.
    all.extend(words("-g 100000 -b:v"));
    all.push(bits.to_string());
    if way != Way::OpenH264 {
        // No more than two pictures can need more than they should.
        let buffer = u64::from(bits) * 2 / u64::from(rate.max(1));
        all.extend(["-maxrate".into(), bits.to_string()]);
        all.extend(["-bufsize".into(), buffer.to_string()]);
    }
    all.extend(words(
        "-flush_packets 1 -flvflags no_duration_filesize -f flv pipe:1",
    ));
    all
}

fn decoder_arguments(width: usize, height: usize) -> Vec<String> {
    let mut all: Vec<String> = words(QUIET).collect();
    // `-fflags nobuffer`, which is often recommended, would lose the first pictures.
    all.extend(words(
        "-probesize 32 -analyzeduration 0 -fpsprobesize 0 -flags low_delay -threads 1 \
         -max_pixels 9000000 -f h264 -i pipe:0 -fps_mode passthrough -f rawvideo -pix_fmt nv12",
    ));
    all.extend(["-s".into(), format!("{width}x{height}")]);
    // Even for raw pictures, there would be several threads, which keep one or more until the next ones come.
    all.extend(words("-threads 1 -flush_packets 1 pipe:1"));
    all
}

/// A program between two pipes, and the threads for them
struct Process {
    child: Option<Child>,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<Vec<u8>>,
    has_failed: bool,
}

impl Process {
    /// `read` takes apart what the program writes, until there is nothing more.
    fn start(
        command: &mut Command,
        (most_in, most_out): (usize, usize),
        wake: Wake,
        read: impl FnOnce(ChildStdout, &dyn Fn(Vec<u8>) -> bool) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .current_dir("/")
            .spawn()?;
        let (input, waiting) = sync_channel::<Vec<u8>>(most_in);
        let (done, output) = sync_channel::<Vec<u8>>(most_out);
        if let Some(mut stdin) = child.stdin.take() {
            widen(&stdin);
            std::thread::spawn(move || {
                for data in waiting {
                    if stdin.write_all(&data).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(stdout) = child.stdout.take() {
            widen(&stdout);
            std::thread::spawn(move || {
                read(stdout, &|data| {
                    let is_there = done.send(data).is_ok();
                    wake();
                    is_there
                });
                // Whoever looks now sees that it has ended.
                drop(done);
                wake();
            });
        }
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || listen(stderr));
        }
        Ok(Self {
            child: Some(child),
            input: Some(input),
            output,
            has_failed: false,
        })
    }
}

impl Coder for Process {
    fn push(&mut self, data: Vec<u8>) -> bool {
        let input = self.input.as_ref();
        input.is_some_and(|input| input.try_send(data).is_ok())
    }

    fn poll(&mut self) -> Option<Output> {
        match self.output.try_recv() {
            Ok(data) => Some(Output::Data(data)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let is_first = !std::mem::replace(&mut self.has_failed, true);
                is_first.then_some(Output::Failed)
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // The end of its input
        self.input = None;
        let Some(mut child) = self.child.take() else {
            return;
        };
        std::thread::spawn(move || {
            let end = Instant::now() + ENDING;
            while Instant::now() < end {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// What it says about errors only matters for whoever looks for one.
fn listen(mut stderr: impl Read) {
    let mut start = Vec::new();
    let _ = stderr.by_ref().take(2000).read_to_end(&mut start);
    if !start.is_empty() {
        tracing::debug!("ffmpeg says {:?}", String::from_utf8_lossy(&start));
    }
    // It would wait for us otherwise.
    let _ = io::copy(&mut stderr, &mut io::sink());
}

#[cfg(target_os = "linux")]
fn widen(pipe: &impl std::os::fd::AsRawFd) {
    // SAFETY: It only changes how much fits into the pipe. If that isn't allowed, it stays as it is.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, PIPE) };
}

#[cfg(not(target_os = "linux"))]
fn widen<T>(_: &T) {}

/// Pictures as they come out of an encoder
fn read_flv(mut stdout: ChildStdout, give: &dyn Fn(Vec<u8>) -> bool) {
    let mut flv = Flv::default();
    let mut part = vec![0; 256 * 1024];
    loop {
        let count = match stdout.read(&mut part) {
            Ok(0) => return,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        match flv.feed(&part[..count]) {
            Ok(all) => {
                if !all.into_iter().all(give) {
                    return;
                }
            }
            Err(e) => {
                tracing::warn!("ffmpeg doesn't write what it should: {e}");
                return;
            }
        }
    }
}

fn encode(program: &Path, way: Way, setup: &Setup, wake: Wake) -> io::Result<Process> {
    let mut command = Command::new(program);
    command.args(encoder_arguments(way, setup));
    Process::start(&mut command, (MOST_RAW, 64), wake, read_flv)
}

#[cfg(target_os = "wasi")]
fn decode(_: &Path, _: (usize, usize), _: Wake) -> io::Result<Process> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "wasi"))]
fn decode(program: &Path, (width, height): (usize, usize), wake: Wake) -> io::Result<Process> {
    let mut command = Command::new(program);
    command
        .args(decoder_arguments(width, height))
        .env_clear()
        .env("LC_ALL", "C");
    limit(&mut command);
    let length = nv12_length(width, height);
    let read = move |mut stdout: ChildStdout, give: &dyn Fn(Vec<u8>) -> bool| {
        loop {
            let mut picture = vec![0; length];
            if stdout.read_exact(&mut picture).is_err() || !give(picture) {
                return;
            }
        }
    };
    Process::start(&mut command, (MOST_CODED, MOST_DECODED), wake, read)
}

/// It can't write any file, and has only few open.
#[cfg(not(target_os = "wasi"))]
fn limit(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    let set = || {
        let limits = [
            (libc::RLIMIT_FSIZE, 0),
            (libc::RLIMIT_CORE, 0),
            (libc::RLIMIT_NOFILE, 64),
        ];
        for (what, most) in limits {
            let limit = libc::rlimit {
                rlim_cur: most,
                rlim_max: most,
            };
            // SAFETY: This is allowed between fork and exec, and only reads `limit`.
            if unsafe { libc::setrlimit(what, &limit) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    // SAFETY: `set` needs no memory and no locks.
    unsafe { command.pre_exec(set) };
}

/// Whether it encodes at all, and gives each picture back before it gets the next one
fn does_work(program: &Path, way: Way) -> bool {
    let setup = Setup {
        width: 640,
        height: 480,
        is_half: false,
        rate: 30,
        bits: 1_000_000,
    };
    let Ok(mut process) = encode(program, way, &setup, Arc::new(|| {})) else {
        return false;
    };
    let end = Instant::now() + TRYING;
    (0..10_u8).all(|i| {
        let picture = vec![i * 20; setup.width * setup.height * 4];
        let left = end.saturating_duration_since(Instant::now());
        process.push(picture) && process.output.recv_timeout(left).is_ok()
    })
}

/// The first way that works here
fn find_way(program: &Path) -> Option<Way> {
    let mut list = Command::new(program);
    list.args(["-hide_banner", "-nostdin", "-encoders"]);
    let list = programs::run(&mut list, Duration::from_secs(5)).ok()?;
    let list = list.text();
    let has = |way: &Way| {
        let is_there = list.split_whitespace().any(|word| word == way.name());
        is_there && (*way != Way::Vaapi || Path::new(VAAPI_DEVICE).exists())
    };
    WAYS.into_iter()
        .filter(has)
        .find(|way| does_work(program, *way))
}

/// What this program is, so that another version is tried anew
fn stamp(program: &Path) -> Option<String> {
    let changed = fs::metadata(program).ok()?.modified().ok()?;
    let changed = changed.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{changed} {}", program.display()))
}

/// What worked before, from `file`, or what works now
fn remembered_way(program: &Path, file: &Path) -> Option<Way> {
    let stamp = stamp(program)?;
    let is_recent = |m: fs::Metadata| m.modified().ok()?.elapsed().ok().map(|e| e < REMEMBERED);
    if fs::metadata(file).ok().and_then(is_recent) == Some(true)
        && let Ok(text) = fs::read_to_string(file)
        && let Some((old, name)) = text.trim_end().rsplit_once('\n')
        && old == stamp
        && let Some(way) = WAYS.into_iter().find(|w| w.name() == name)
    {
        return Some(way);
    }
    let way = find_way(program);
    tracing::info!("videos are encoded with {way:?}");
    if let Some(way) = way {
        let written = files::store(file, format!("{stamp}\n{}\n", way.name()));
        if let Err(e) = written {
            tracing::warn!("can't remember how videos are encoded: {e}");
        }
    }
    way
}

/// Encodes and decodes with `ffmpeg`, if it is there. Cloning it is cheap.
#[derive(Clone)]
pub struct Ffmpeg {
    program: Option<PathBuf>,
    /// Finding out takes a moment, so there are no videos until then.
    way: Arc<OnceLock<Option<Way>>>,
    wake: Wake,
}

impl Ffmpeg {
    /// `wake` is called from other threads whenever there is something to [`Coder::poll`]. It has to be quick.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            program: component::program("ffmpeg"),
            way: Arc::default(),
            wake: Arc::new(wake),
        }
    }

    /// Whether videos can be shown
    pub fn can_decode(&self) -> bool {
        self.program.is_some()
    }

    /// Find out how videos can be encoded, in a thread. Without this, there is no encoder.
    pub fn look_for_encoder(&self) {
        let Some(program) = self.program.clone() else {
            return;
        };
        let way = self.way.clone();
        std::thread::spawn(move || {
            let file = folders::cache().join("byo-os/video-encoder");
            way.get_or_init(|| remembered_way(&program, &file));
        });
    }
}

impl Codec for Ffmpeg {
    fn encoder(&mut self, setup: &Setup) -> Option<Box<dyn Coder>> {
        let program = self.program.as_ref()?;
        let way = (*self.way.get()?)?;
        started(encode(program, way, setup, self.wake.clone()))
    }

    fn decoder(&mut self, width: usize, height: usize) -> Option<Box<dyn Coder>> {
        let program = self.program.as_ref()?;
        started(decode(program, (width, height), self.wake.clone()))
    }
}

fn started(process: io::Result<Process>) -> Option<Box<dyn Coder>> {
    match process {
        Ok(process) => Some(Box::new(process)),
        Err(e) => {
            tracing::warn!("can't start ffmpeg: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yuv::from_nv12;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SETUP: Setup = Setup {
        width: 640,
        height: 360,
        is_half: false,
        rate: 30,
        bits: 4_000_000,
    };

    fn program() -> Option<PathBuf> {
        let program = component::program("ffmpeg");
        if program.is_none() {
            eprintln!("skipped, as ffmpeg isn't installed");
        }
        program
    }

    /// A program of our own that stands for a broken `ffmpeg`
    fn broken(name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("byo-frames-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Another test may start something right while the script is written, which then still has it open for a moment.
    fn start(program: &Path, wake: &Wake) -> Process {
        loop {
            match encode(program, Way::X264, &SETUP, wake.clone()) {
                Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                started => return started.unwrap(),
            }
        }
    }

    fn wait(coder: &mut dyn Coder, patience: Duration) -> Option<Output> {
        let end = Instant::now() + patience;
        while Instant::now() < end {
            if let Some(output) = coder.poll() {
                return Some(output);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn arguments() {
        let all = encoder_arguments(Way::X264, &SETUP).join(" ");
        assert!(all.contains("-video_size 640x360 -framerate 30 -i pipe:0"));
        assert!(all.contains("-b:v 4000000 -maxrate 4000000 -bufsize 266666"));
        let small = Setup {
            is_half: true,
            ..SETUP
        };
        let all = encoder_arguments(Way::Vaapi, &small).join(" ");
        assert!(
            all.contains("scale=320:180:out_color_matrix=bt709"),
            "{all}"
        );
        assert!(all.contains("format=nv12,hwupload"));
        let all = decoder_arguments(64, 32).join(" ");
        assert!(all.contains("-f h264 -i pipe:0") && all.contains("-s 64x32"));
        assert!(!all.contains("nobuffer"));
        // For the decoder, and for what writes the pictures
        assert!(all.ends_with("-threads 1 -flush_packets 1 pipe:1"));
        assert_eq!(all.matches("-threads 1").count(), 2);
    }

    /// Color bars that get lighter with each picture
    fn picture(step: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..SETUP.height {
            for x in 0..SETUP.width {
                let on = |bit: usize| ((x / 80) >> bit & 1) as u8 * (100 + step as u8 * 4) + 16;
                out.extend([on(0), on(1), on(2), 0]);
            }
        }
        out
    }

    #[test]
    fn there_and_back() {
        let Some(program) = program() else { return };
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let wake: Wake = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        if !does_work(&program, Way::X264) {
            eprintln!("skipped, as this ffmpeg can't encode with libx264");
            return;
        }
        for is_half in [false, true] {
            let setup = Setup { is_half, ..SETUP };
            let mut encoder = encode(&program, Way::X264, &setup, wake.clone()).unwrap();
            let size = (SETUP.width, SETUP.height);
            let mut decoder = decode(&program, size, wake.clone()).unwrap();
            let mut shown = Vec::new();
            for step in 0..12 {
                assert!(encoder.push(picture(step)));
                // Nothing is held back.
                let Some(Output::Data(coded)) = wait(&mut encoder, Duration::from_secs(20)) else {
                    panic!("no picture {step}");
                };
                assert!(decoder.push(coded));
            }
            // Also the last one, although nothing comes after it
            while shown.len() < 12 {
                match wait(&mut decoder, Duration::from_secs(20)) {
                    Some(Output::Data(data)) => shown.push(data),
                    other => panic!("{other:?} after {}", shown.len()),
                }
            }
            // The first one is there, too, with the same colors. In the middle of a bar, nothing is blurry.
            for (step, data) in shown.iter().enumerate() {
                let pixels = from_nv12(data, SETUP.width, SETUP.height).unwrap();
                let original = picture(step);
                for bar in 0..8 {
                    let at = 180 * SETUP.width + bar * 80 + 40;
                    let there = pixels[at].to_le_bytes();
                    let here = &original[at * 4..at * 4 + 3];
                    let error = here.iter().zip(there).map(|(a, b)| a.abs_diff(b)).max();
                    assert!(error.unwrap() <= 6, "{step}, {bar}: {here:?} {there:?}");
                }
            }
        }
        assert!(wakes.load(Ordering::Relaxed) > 40);
    }

    #[test]
    fn it_is_remembered() {
        let Some(program) = program() else { return };
        let folder = std::env::temp_dir().join(format!("byo-way-{}", std::process::id()));
        let file = folder.join("encoder");
        let way = remembered_way(&program, &file);
        if let Some(way) = way {
            let text = fs::read_to_string(&file).unwrap();
            assert!(text.ends_with(&format!("\n{}\n", way.name())));
            // Without trying it again
            let other = text.replace(way.name(), "libopenh264");
            fs::write(&file, other).unwrap();
            assert_eq!(remembered_way(&program, &file), Some(Way::OpenH264));
            // This was for another program.
            fs::write(&file, "1 /bin/ffmpeg\nlibopenh264\n").unwrap();
            assert_eq!(remembered_way(&program, &file), Some(way));
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn programs_that_are_broken() {
        let wake: Wake = Arc::new(|| {});
        assert!(
            encode(
                Path::new("/nowhere/ffmpeg"),
                Way::X264,
                &SETUP,
                wake.clone()
            )
            .is_err()
        );
        // It ends at once, writes something else, or half of a picture.
        for (name, script) in [
            ("ends", "exit 1"),
            ("nonsense", "echo this is not a video at all"),
            (
                "half",
                "printf 'FLV\\001\\001\\000\\000\\000\\011\\000\\000\\000\\000\\011\\000'",
            ),
        ] {
            let program = broken(name, script);
            let mut coder = start(&program, &wake);
            coder.push(vec![0; 100]);
            let output = wait(&mut coder, Duration::from_secs(5));
            assert_eq!(output, Some(Output::Failed), "{name}");
            assert!(coder.poll().is_none());
        }
        // It hangs, so there is nothing at some point, and it ends with the coder.
        let program = broken("hangs", "exec sleep 60");
        let mut coder = start(&program, &wake);
        while coder.push(vec![0; 2 << 20]) {}
        assert!(coder.poll().is_none());
        let id = coder.child.as_ref().unwrap().id() as libc::pid_t;
        drop(coder);
        let end = Instant::now() + Duration::from_secs(5);
        // SAFETY: Signal 0 only asks whether it is there.
        while unsafe { libc::kill(id, 0) } == 0 {
            assert!(Instant::now() < end, "it is still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        let folder = program.parent().unwrap();
        let _ = fs::remove_dir_all(folder);
    }
}
