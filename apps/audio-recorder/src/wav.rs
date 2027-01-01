//! WAV files that can be used at any time while they are written.
//!
//! The start of such a file says how long it is. That is written anew each second, and if the
//! last time is missing after a crash, the length of the file says it as well.

use byo_kit::tr;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// What comes before the samples in files that we write
const HEADER: u64 = 44;

/// Lengths have 32 bits.
const MOST: u64 = u32::MAX as u64 - 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    /// 16 or 24
    pub bits: u16,
}

impl Format {
    /// The bytes of one moment, with all channels
    fn frame(self) -> u64 {
        u64::from(self.channels) * u64::from(self.bits / 8)
    }

    fn is_known(self) -> bool {
        self.rate > 0 && self.channels > 0 && matches!(self.bits, 16 | 24)
    }

    fn header(self, length: u64) -> Vec<u8> {
        let length = length.min(MOST) as u32;
        let frame = self.frame() as u16;
        let mut header = b"RIFF".to_vec();
        header.extend((length + 36).to_le_bytes());
        header.extend(b"WAVEfmt ");
        header.extend(16_u32.to_le_bytes());
        header.extend(1_u16.to_le_bytes());
        header.extend(self.channels.to_le_bytes());
        header.extend(self.rate.to_le_bytes());
        header.extend((self.rate * u32::from(frame)).to_le_bytes());
        header.extend(frame.to_le_bytes());
        header.extend(self.bits.to_le_bytes());
        header.extend(b"data");
        header.extend(length.to_le_bytes());
        header
    }

    fn write(self, sample: f32, to: &mut Vec<u8>) {
        let sample = f64::from(sample.clamp(-1.0, 1.0));
        match self.bits {
            16 => to.extend(((sample * 32_767.0).round() as i16).to_le_bytes()),
            _ => to.extend(&((sample * 8_388_607.0).round() as i32).to_le_bytes()[..3]),
        }
    }
}

pub struct Writer {
    file: File,
    format: Format,
    length: u64,
}

impl Writer {
    /// It has to be a new file.
    pub fn create(path: &Path, format: Format) -> io::Result<Self> {
        let mut file = File::create_new(path)?;
        file.write_all(&format.header(0))?;
        Ok(Self {
            file,
            format,
            length: 0,
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let mut data = Vec::with_capacity(samples.len() * 3);
        for sample in samples {
            self.format.write(*sample, &mut data);
        }
        if self.length + data.len() as u64 > MOST {
            return Err(io::Error::other(tr!(
                "the maximum length of a WAV file was reached"
            )));
        }
        self.file.write_all(&data)?;
        self.length += data.len() as u64;
        Ok(())
    }

    /// Say how long it is by now, and have all of it on the disk.
    pub fn sync(&mut self) -> io::Result<()> {
        let header = self.format.header(self.length);
        self.file.rewind()?;
        self.file.write_all(&header)?;
        self.file.seek(SeekFrom::End(0))?;
        self.file.sync_data()
    }

    pub fn seconds(&self) -> f64 {
        self.length as f64 / self.format.frame() as f64 / f64::from(self.format.rate)
    }
}

/// What is in a file, and where
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub format: Format,
    start: u64,
    /// Of the samples, in bytes
    length: u64,
}

impl Info {
    pub fn seconds(&self) -> f64 {
        self.moments() as f64 / f64::from(self.format.rate)
    }

    fn moments(&self) -> u64 {
        self.length / self.format.frame()
    }

    fn at(&self, seconds: f64) -> u64 {
        let moment = (seconds.max(0.0) * f64::from(self.format.rate)).round() as u64;
        moment.min(self.moments())
    }
}

fn wrong(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Read the start of a file. There can be more parts than those that we write.
pub fn info(path: &Path) -> io::Result<Info> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut start = [0; 12];
    file.read_exact(&mut start)?;
    if &start[..4] != b"RIFF" || &start[8..] != b"WAVE" {
        return Err(wrong(tr!("not a WAV file")));
    }
    let mut format = None;
    let mut at = 12;
    loop {
        let mut head = [0; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let [a, b, c, d, length @ ..] = head;
        let length = u64::from(u32::from_le_bytes(length));
        at += 8;
        match &[a, b, c, d] {
            b"fmt " if length >= 16 => {
                let mut data = [0; 16];
                file.read_exact(&mut data)?;
                let short = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
                let rate = [data[4], data[5], data[6], data[7]];
                format = Some(Format {
                    rate: u32::from_le_bytes(rate),
                    channels: short(2),
                    bits: short(14),
                });
                // Whole numbers, or whatever the rest of it says, which is that for 24 bits
                if !matches!(short(0), 1 | 0xfffe) {
                    return Err(wrong("unsupported sample format"));
                }
            }
            b"data" => {
                let format = format.filter(|f| f.is_known());
                let format = format.ok_or_else(|| wrong("unsupported sample format"))?;
                // It can say that there is more than there is, and not the other way around.
                let length = length.min(size.saturating_sub(at));
                return Ok(Info {
                    format,
                    start: at,
                    length: length - length % format.frame(),
                });
            }
            _ => {}
        }
        at += length + length % 2;
    }
}

/// Correct the length of a file that we have written before a crash.
pub fn repair(path: &Path) -> io::Result<Info> {
    let known = info(path)?;
    if known.start != HEADER {
        return Err(wrong(tr!("not recorded with this app")));
    }
    let mut file = File::options().write(true).open(path)?;
    let size = file.metadata()?.len();
    let length = size.saturating_sub(HEADER);
    let length = length - length % known.format.frame();
    file.write_all(&known.format.header(length))?;
    file.set_len(HEADER + length)?;
    file.sync_all()?;
    Ok(Info { length, ..known })
}

fn samples_from(path: &Path, info: &Info, moment: u64) -> io::Result<BufReader<File>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(info.start + moment * info.format.frame()))?;
    Ok(BufReader::with_capacity(256 * 1024, file))
}

/// The loudest sample in each of `count` parts of a file, from 0 to 1
pub fn peaks(path: &Path, count: usize) -> io::Result<Vec<f32>> {
    let info = info(path)?;
    let moments = info.moments();
    let mut reader = samples_from(path, &info, 0)?;
    let frame = info.format.frame();
    let mut peaks = Vec::with_capacity(count);
    let mut buffer = Vec::new();
    for i in 0..count as u64 {
        let end = |i: u64| u128::from(moments) * u128::from(i) / count.max(1) as u128;
        let mut left = (end(i + 1) - end(i)) as u64 * frame;
        let mut peak = 0.0_f32;
        while left > 0 {
            // Whole moments, and not a gigabyte at once
            let next = left.min(frame * 65_536);
            buffer.resize(next as usize, 0);
            reader.read_exact(&mut buffer)?;
            peak = peak.max(loudest(&buffer, info.format.bits));
            left -= next;
        }
        peaks.push(peak);
    }
    Ok(peaks)
}

fn loudest(data: &[u8], bits: u16) -> f32 {
    match bits {
        16 => {
            let samples = data.as_chunks::<2>().0.iter();
            let samples = samples.map(|b| i16::from_le_bytes(*b).unsigned_abs());
            f32::from(samples.max().unwrap_or(0)) / 32_768.0
        }
        _ => {
            let samples = data.as_chunks::<3>().0.iter();
            let samples =
                samples.map(|[a, b, c]| i32::from_le_bytes([0, *a, *b, *c]).unsigned_abs());
            (f64::from(samples.max().unwrap_or(0)) / 2_147_483_648.0) as f32
        }
    }
}

/// Write only a part of a file, in seconds, to a new one.
pub fn cut(from: &Path, to: &Path, start: f64, end: f64) -> io::Result<()> {
    let info = info(from)?;
    let (start, end) = (info.at(start), info.at(end));
    if end <= start {
        return Err(wrong(tr!("nothing would be left")));
    }
    let length = (end - start) * info.format.frame();
    let mut out = BufWriter::new(File::create(to)?);
    out.write_all(&info.format.header(length))?;
    let mut samples = samples_from(from, &info, start)?.take(length);
    if io::copy(&mut samples, &mut out)? != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const VOICE: Format = Format {
        rate: 1000,
        channels: 1,
        bits: 16,
    };
    const MUSIC: Format = Format {
        rate: 1000,
        channels: 2,
        bits: 24,
    };

    fn file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("byo-wav-{name}-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn written_and_read() {
        for (name, format) in [("voice", VOICE), ("music", MUSIC)] {
            let path = file(name);
            let mut writer = Writer::create(&path, format).unwrap();
            let channels = usize::from(format.channels);
            writer.write(&vec![0.5; 1000 * channels]).unwrap();
            writer.write(&vec![-1.0; 1000 * channels]).unwrap();
            assert_eq!(writer.seconds(), 2.0);
            writer.sync().unwrap();
            let info = info(&path).unwrap();
            assert_eq!((info.format, info.seconds()), (format, 2.0));
            let peaks = peaks(&path, 4).unwrap();
            for (peak, expected) in peaks.iter().zip([0.5, 0.5, 1.0, 1.0]) {
                assert!((peak - expected).abs() < 0.001, "{peaks:?}");
            }
            assert!(Writer::create(&path, format).is_err(), "it isn't replaced");
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn after_a_crash() {
        let path = file("crash");
        let mut writer = Writer::create(&path, MUSIC).unwrap();
        writer.write(&vec![0.1; 2000]).unwrap();
        writer.sync().unwrap();
        // This isn't in the header, and the last moment isn't complete.
        writer.write(&vec![0.1; 1000]).unwrap();
        writer.file.write_all(&[1, 2]).unwrap();
        drop(writer);
        assert_eq!(info(&path).unwrap().seconds(), 1.0);
        assert_eq!(repair(&path).unwrap().seconds(), 1.5);
        assert_eq!(info(&path).unwrap().seconds(), 1.5);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 1500 * 6);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_crash_before_the_first_second() {
        let path = file("early");
        let mut writer = Writer::create(&path, VOICE).unwrap();
        writer.write(&[0.1; 100]).unwrap();
        drop(writer);
        assert_eq!(repair(&path).unwrap().seconds(), 0.1);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn cutting() {
        let (path, part) = (file("whole"), file("part"));
        let mut writer = Writer::create(&path, VOICE).unwrap();
        let samples: Vec<f32> = (0..3000).map(|i| (i / 1000) as f32 * 0.25).collect();
        writer.write(&samples).unwrap();
        writer.sync().unwrap();
        cut(&path, &part, 1.0, 2.0).unwrap();
        assert_eq!(info(&part).unwrap().seconds(), 1.0);
        assert!((peaks(&part, 1).unwrap()[0] - 0.25).abs() < 0.001);
        // More than there is
        cut(&path, &part, 2.5, 99.0).unwrap();
        assert_eq!(info(&part).unwrap().seconds(), 0.5);
        assert!(cut(&path, &part, 2.0, 2.0).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&part).unwrap();
    }

    #[test]
    fn other_files() {
        let path = file("other");
        std::fs::write(&path, b"RIFF\x04\0\0\0WAVE").unwrap();
        assert!(info(&path).is_err());
        std::fs::write(&path, b"nothing of that kind").unwrap();
        assert!(info(&path).is_err());
        // Something else before the samples, of an odd length
        let mut data = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0".to_vec();
        data.extend(&VOICE.header(4)[12..]);
        data.extend([1, 0, 2, 0]);
        std::fs::write(&path, &data).unwrap();
        assert_eq!(info(&path).unwrap().seconds(), 0.002);
        assert!(repair(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
