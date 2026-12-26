//! Small pictures of videos and how loud they are, which threads get from `ffmpeg` one after the other.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut};

use crate::media::Media;
use crate::time::Time;
use crate::timeline::{PEAKS, PICTURES};
use crate::tools;

/// How high small pictures are in pixels: twice as high as they are shown
const HEIGHT: u32 = PICTURES as u32 * 2;
/// How many are kept
const MOST: usize = 600;
/// Samples per second to find out how loud something is
const SAMPLES: usize = 8000;

/// How wide a small picture is on the timeline
pub fn width(media: &Media) -> f64 {
    let size = media.size().unwrap_or((1.0, 1.0));
    (PICTURES * size.0 / size.1)
        .clamp(PICTURES / 4.0, PICTURES * 4.0)
        .round()
}

pub type Wanted = (PathBuf, Time);

/// What is needed now, the most important first. What isn't seen any more is forgotten before anyone has made it.
#[derive(Clone, Default)]
pub struct Queue(Arc<(Mutex<Work>, Condvar)>);

#[derive(Default)]
struct Work {
    wanted: Vec<Wanted>,
    /// It is being made.
    busy: Option<Wanted>,
}

impl Queue {
    pub fn set(&self, mut wanted: Vec<Wanted>) {
        let (work, changed) = &*self.0;
        let mut work = work.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.retain(|w| Some(w) != work.busy.as_ref());
        work.wanted = wanted;
        changed.notify_one();
    }

    /// Wait for the next one.
    fn next(&self) -> Wanted {
        let (work, changed) = &*self.0;
        let mut work = work.lock().unwrap_or_else(PoisonError::into_inner);
        work.busy = None;
        while work.wanted.is_empty() {
            work = changed.wait(work).unwrap_or_else(PoisonError::into_inner);
        }
        let next = work.wanted.remove(0);
        work.busy = Some(next.clone());
        next
    }
}

/// Make small pictures as long as someone takes them.
pub fn work(queue: &Queue, mut give: impl FnMut(Wanted, Option<Picture>) -> bool) {
    loop {
        let (path, time) = queue.next();
        let picture = picture(&path, time);
        if !give((path, time), picture) {
            return;
        }
    }
}

fn words(all: &[&str]) -> Vec<OsString> {
    all.iter().map(OsString::from).collect()
}

fn picture(path: &Path, time: Time) -> Option<Picture> {
    let mut args = words(&["-ss", &time.decimal()]);
    args.extend(words(&tools::FILES_ONLY));
    args.extend(words(&["-threads", "2", "-i"]));
    args.push(path.into());
    let scale = format!("scale=-2:{HEIGHT}:flags=bilinear,setsar=1");
    args.extend(words(&["-map", "0:V:0", "-frames:v", "1", "-vf", &scale]));
    // The size is in front of the pixels then.
    args.extend(words(&[
        "-c:v",
        "pam",
        "-pix_fmt",
        "rgba",
        "-f",
        "image2pipe",
        "pipe:1",
    ]));
    let mut data = Vec::new();
    let result = tools::read(&args, |part| {
        data.extend_from_slice(part);
        data.len() < 64 << 20
    });
    result.ok()?;
    parse(&data)
}

/// A picture in the format PAM, with four bytes for each pixel
fn parse(data: &[u8]) -> Option<Picture> {
    const END: &[u8] = b"ENDHDR\n";
    let end = data.windows(END.len()).take(1024).position(|w| w == END)?;
    let head = std::str::from_utf8(&data[..end]).ok()?;
    let number = |name: &str| -> Option<u32> {
        let line = head.lines().find_map(|l| l.strip_prefix(name))?;
        line.trim().parse().ok()
    };
    let (width, height) = (number("WIDTH ")?, number("HEIGHT ")?);
    if number("DEPTH ")? != 4 || width == 0 || height == 0 || width > 8192 || height > 8192 {
        return None;
    }
    let pixels = &data[end + END.len()..];
    let rgba = pixels.get(..width as usize * height as usize * 4)?.to_vec();
    Some(Picture {
        width,
        height,
        rgba,
    })
}

struct Kept {
    /// Nothing if there is no picture then
    image: Option<Image>,
    /// When it was needed last
    used: u64,
}

/// The small pictures that there are
#[derive(Default)]
pub struct Pictures {
    all: HashMap<PathBuf, HashMap<Time, Kept>>,
    count: usize,
    now: u64,
}

impl Pictures {
    pub fn add(&mut self, (path, time): Wanted, picture: Option<Picture>, out: &SharedOut) {
        let image = picture.map(|p| out.lock().upload(&p));
        let kept = Kept {
            image,
            used: self.now,
        };
        match self.all.entry(path).or_default().insert(time, kept) {
            Some(old) => forget(old, out),
            None => self.count += 1,
        }
    }

    pub fn has(&self, path: &Path, time: Time) -> bool {
        self.all
            .get(path)
            .is_some_and(|all| all.contains_key(&time))
    }

    /// The picture at a time, or the one that is the closest to it
    pub fn get(&mut self, path: &Path, time: Time) -> Option<&Image> {
        let all = self.all.get_mut(path)?;
        let there = all.iter().filter(|(_, k)| k.image.is_some());
        let closest = *there.min_by_key(|(t, _)| (**t - time).0.abs())?.0;
        let kept = all.get_mut(&closest)?;
        kept.used = self.now;
        kept.image.as_ref()
    }

    /// Something new is drawn.
    pub fn begin(&mut self) {
        self.now += 1;
    }

    /// Delete those that weren't needed for the longest time, once nothing shows them any more.
    pub fn clean(&mut self, out: &SharedOut) {
        if self.count <= MOST {
            return;
        }
        let mut used: Vec<_> = self
            .all
            .values()
            .flat_map(HashMap::values)
            .map(|k| k.used)
            .collect();
        used.sort_unstable();
        // Those of now stay in any case.
        let limit = used[used.len() - MOST / 2].min(self.now);
        for all in self.all.values_mut() {
            let old: Vec<_> = all.extract_if(|_, k| k.used < limit).collect();
            self.count -= old.len();
            old.into_iter().for_each(|(_, kept)| forget(kept, out));
        }
    }
}

fn forget(kept: Kept, out: &SharedOut) {
    if let Some(image) = kept.image {
        out.lock().forget(image);
    }
}

/// Find out how loud a sound of a file is in each part of a second. `give` gets more and more of it.
pub fn listen(
    path: &Path,
    track: usize,
    mut give: impl FnMut(&[u8]) -> bool,
) -> Result<(), String> {
    let mut args = words(&tools::FILES_ONLY);
    args.extend(words(&["-i"]));
    args.push(path.into());
    let (map, rate) = (format!("0:a:{track}"), SAMPLES.to_string());
    args.extend(words(&["-map", &map, "-ac", "1", "-ar", &rate]));
    args.extend(words(&["-f", "s16le", "pipe:1"]));
    let mut meter = Meter::default();
    let mut told = 0;
    tools::read(&args, |part| {
        meter.add(part);
        // A minute at a time is enough.
        if meter.peaks.len() - told < 60 * PEAKS as usize {
            return true;
        }
        told = meter.peaks.len();
        give(&meter.peaks)
    })?;
    meter.end();
    give(&meter.peaks);
    Ok(())
}

/// Finds the loudest sample of each part of a second.
#[derive(Default)]
struct Meter {
    peaks: Vec<u8>,
    most: u16,
    count: usize,
    /// Half of a sample
    rest: Option<u8>,
}

impl Meter {
    fn add(&mut self, data: &[u8]) {
        for byte in data {
            let Some(low) = self.rest.take() else {
                self.rest = Some(*byte);
                continue;
            };
            let sample = i16::from_le_bytes([low, *byte]);
            self.most = self.most.max(sample.unsigned_abs());
            self.count += 1;
            if self.count == SAMPLES / PEAKS as usize {
                self.end();
            }
        }
    }

    fn end(&mut self) {
        if self.count > 0 {
            self.peaks.push((self.most >> 7).min(255) as u8);
        }
        (self.most, self.count) = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::tests::made;
    use crate::time::Rate;
    use byo_kit::out::test_out;

    #[test]
    fn pictures_with_a_head() {
        let mut data =
            b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n".to_vec();
        data.extend([1, 2, 3, 4, 5, 6, 7]);
        assert!(parse(&data).is_none(), "the last byte isn't there");
        data.push(8);
        let picture = parse(&data).unwrap();
        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.rgba, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(parse(b"").is_none());
        assert!(parse(b"P7\nWIDTH 99999\nHEIGHT 1\nDEPTH 4\nENDHDR\n").is_none());
    }

    #[test]
    fn how_loud_it_is() {
        let mut meter = Meter::default();
        let part = SAMPLES / PEAKS as usize;
        let mut data: Vec<u8> = Vec::new();
        data.extend(16_384_i16.to_le_bytes());
        data.extend(vec![0; 2 * (part - 1)]);
        data.extend(i16::MIN.to_le_bytes());
        // In pieces of any size
        data.chunks(7).for_each(|part| meter.add(part));
        meter.end();
        meter.end();
        assert_eq!(meter.peaks, [128, 255]);
    }

    #[test]
    fn the_closest_picture() {
        let (out, take) = test_out();
        let mut pictures = Pictures::default();
        let path = Path::new("/a");
        assert!(pictures.get(path, Time::ZERO).is_none());
        let picture = || Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        let at = |s: usize| Time::from_seconds(s as f64);
        for i in 0..=MOST {
            pictures.begin();
            pictures.add((path.into(), at(i)), Some(picture()), &out);
        }
        pictures.add((path.into(), at(9000)), None, &out);
        assert!(pictures.has(path, at(9000)));
        assert!(pictures.get(path, at(9000)).is_some(), "the one before it");
        take();
        pictures.clean(&out);
        assert!(take().contains("a=d"));
        assert!(!pictures.has(path, at(0)) && pictures.has(path, at(MOST)));
        assert!(pictures.count <= MOST);
        assert_eq!(pictures.count, pictures.all[path].len());
    }

    #[test]
    fn how_wide_they_are() {
        let width = |size| width(&made("a", 1, size, Rate::new(25, 1)));
        assert_eq!(width((1920, 1080)), 78.0);
        assert_eq!(width((10, 10_000)), 11.0);
    }

    #[test]
    fn only_the_newest_wishes_count() {
        let queue = Queue::default();
        let one = |n: i64| (PathBuf::from("/a"), Time(n));
        queue.set(vec![one(1), one(2)]);
        queue.set(vec![one(3), one(4)]);
        assert_eq!(queue.next(), one(3));
        // The first one is being made.
        queue.set(vec![one(3), one(4)]);
        assert_eq!(queue.next(), one(4));
    }
}
