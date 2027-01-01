//! The few functions of the C library of sherpa-onnx that we need, and the program that uses them: this one, started once more
//! with `--recognize`. If something goes wrong in there, only that ends, and what was loaded doesn't stay in memory.
//!
//! The server that sherpa-onnx has for this can be reached by the whole network in the versions there are, so it isn't used.
//!
//! What is here has to be exactly as in `c-api.h` of the version in `services/components/list/sherpa-onnx.toml`.

use std::ffi::{CStr, CString, c_char, c_float, c_void};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;

use libloading::Library;

use crate::listen::RATE;
use byo_kit::tr_later;

type Text = *const c_char;

// Only the library reads what is in these.
#[allow(dead_code)]
#[repr(C)]
struct Transducer {
    encoder: Text,
    decoder: Text,
    joiner: Text,
}

#[allow(dead_code)]
#[repr(C)]
struct ModelConfig {
    transducer: Transducer,
    paraformer: [Text; 2],
    zipformer2_ctc: Text,
    tokens: Text,
    threads: i32,
    provider: Text,
    debug: i32,
    model_type: Text,
    modeling_unit: Text,
    bpe_vocab: Text,
    tokens_buffer: Text,
    tokens_buffer_size: i32,
    nemo_ctc: Text,
    t_one_ctc: Text,
    kaldi: Text,
}

#[allow(dead_code)]
#[repr(C)]
struct Config {
    rate: i32,
    features: i32,
    model: ModelConfig,
    method: Text,
    active_paths: i32,
    has_endpoints: i32,
    rules: [c_float; 3],
    hotwords_file: Text,
    hotwords_score: c_float,
    ctc_graph: Text,
    ctc_active: i32,
    rule_fsts: Text,
    rule_fars: Text,
    blank_penalty: c_float,
    hotwords: Text,
    hotwords_size: i32,
    homophones: [Text; 3],
}

/// Only its start, as we never make one
#[repr(C)]
struct Found {
    text: Text,
}

type Object = *const c_void;

/// The functions that we use. They are only valid as long as the library is there.
struct Functions {
    create: unsafe extern "C" fn(*const Config) -> Object,
    destroy: unsafe extern "C" fn(Object),
    new_stream: unsafe extern "C" fn(Object) -> Object,
    end_stream: unsafe extern "C" fn(Object),
    set_option: unsafe extern "C" fn(Object, Text, Text),
    accept: unsafe extern "C" fn(Object, i32, *const f32, i32),
    finish: unsafe extern "C" fn(Object),
    is_ready: unsafe extern "C" fn(Object, Object) -> i32,
    decode: unsafe extern "C" fn(Object, Object),
    result: unsafe extern "C" fn(Object, Object) -> *const Found,
    end_result: unsafe extern "C" fn(*const Found),
}

macro_rules! functions {
    ($library:ident, $($field:ident $name:literal),* $(,)?) => {
        Functions { $($field: {
            // SAFETY: The types are those of the header.
            *unsafe { $library.get(concat!("SherpaOnnx", $name, "\0").as_bytes()) }
                .map_err(|e| e.to_string())?
        }),* }
    };
}

/// A model that is in memory
struct Recognizer {
    functions: Functions,
    object: Object,
    language: CString,
    /// It has to go last.
    _library: Library,
}

/// How much silence there is before and after a sentence, as first and last words get lost without it
const BEFORE: usize = RATE as usize / 2;
const AFTER: usize = RATE as usize * 2 / 3;

impl Recognizer {
    fn open(library: &Path, model: &Path, language: &str) -> Result<Self, String> {
        // SAFETY: It is the library that we have checked, which does nothing odd when it is loaded.
        let library = unsafe { Library::new(library) }.map_err(|e| e.to_string())?;
        let functions = functions!(
            library,
            create "CreateOnlineRecognizer",
            destroy "DestroyOnlineRecognizer",
            new_stream "CreateOnlineStream",
            end_stream "DestroyOnlineStream",
            set_option "OnlineStreamSetOption",
            accept "OnlineStreamAcceptWaveform",
            finish "OnlineStreamInputFinished",
            is_ready "IsOnlineStreamReady",
            decode "DecodeOnlineStream",
            result "GetOnlineStreamResult",
            end_result "DestroyOnlineRecognizerResult",
        );
        let text = |text: &str| CString::new(text).map_err(|e| e.to_string());
        let file = |name: &str| text(&model.join(name).to_string_lossy());
        let encoder = file("encoder.onnx")?;
        let decoder = file("decoder.onnx")?;
        let joiner = file("joiner.onnx")?;
        let tokens = file("tokens.txt")?;
        // All of them would make everything else slow.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        // SAFETY: All of it is numbers and pointers, and the header says to begin with zeros.
        let mut config: Config = unsafe { std::mem::zeroed() };
        config.rate = RATE as i32;
        config.features = 80;
        config.model.transducer = Transducer {
            encoder: encoder.as_ptr(),
            decoder: decoder.as_ptr(),
            joiner: joiner.as_ptr(),
        };
        config.model.tokens = tokens.as_ptr();
        config.model.threads = threads.saturating_sub(2).clamp(1, 4) as i32;
        config.model.provider = c"cpu".as_ptr();
        config.method = c"greedy_search".as_ptr();
        // SAFETY: It copies what it needs. The texts live until the end of this function.
        let object = unsafe { (functions.create)(&raw const config) };
        if object.is_null() {
            return Err(tr_later!("The speech model can’t be opened.").to_owned());
        }
        Ok(Self {
            functions,
            object,
            language: text(language)?,
            _library: library,
        })
    }

    fn sentence(&self) -> Sentence<'_> {
        // SAFETY: The recognizer is there for as long as the sentence.
        let stream = unsafe { (self.functions.new_stream)(self.object) };
        let sentence = Sentence { of: self, stream };
        // Models for one language don't care.
        // SAFETY: Both are texts that end with 0, and are copied.
        unsafe {
            (self.functions.set_option)(stream, c"language".as_ptr(), self.language.as_ptr());
        }
        sentence.accept(&[0.0; BEFORE]);
        sentence
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        // SAFETY: Nobody has it any more.
        unsafe { (self.functions.destroy)(self.object) };
    }
}

struct Sentence<'a> {
    of: &'a Recognizer,
    stream: Object,
}

impl Sentence<'_> {
    fn accept(&self, samples: &[f32]) {
        for part in samples.chunks(RATE as usize) {
            // SAFETY: There are as many samples as it says, and they are copied.
            unsafe {
                (self.of.functions.accept)(
                    self.stream,
                    RATE as i32,
                    part.as_ptr(),
                    part.len() as i32,
                );
            }
        }
    }

    fn text(&self) -> String {
        let Functions {
            is_ready,
            decode,
            result,
            end_result,
            ..
        } = &self.of.functions;
        // SAFETY: Both objects are there. The result is ours until we give it back, and so is its text.
        unsafe {
            while is_ready(self.of.object, self.stream) != 0 {
                decode(self.of.object, self.stream);
            }
            let found = result(self.of.object, self.stream);
            if found.is_null() {
                return String::new();
            }
            let text = match (*found).text {
                text if text.is_null() => String::new(),
                text => CStr::from_ptr(text).to_string_lossy().into_owned(),
            };
            end_result(found);
            text
        }
    }

    fn end(self) -> String {
        self.accept(&[0.0; AFTER]);
        // SAFETY: Nothing comes after that.
        unsafe { (self.of.functions.finish)(self.stream) };
        self.text()
    }
}

impl Drop for Sentence<'_> {
    fn drop(&mut self) {
        // SAFETY: Nobody else has it.
        unsafe { (self.of.functions.end_stream)(self.stream) };
    }
}

// -- What both programs say to each other ----------------------------------------------

/// What comes instead of a number of samples
pub const END: u32 = 0;
pub const FORGET: u32 = u32::MAX;

/// Nobody sends more at once.
const MOST: u32 = RATE * 60;

/// Samples, with how many there are before them
pub fn write_samples(to: &mut impl Write, samples: &[f32]) -> io::Result<()> {
    for part in samples.chunks(MOST as usize) {
        let mut data = Vec::with_capacity(4 + part.len() * 4);
        data.extend((part.len() as u32).to_le_bytes());
        data.extend(part.iter().flat_map(|s| s.to_le_bytes()));
        to.write_all(&data)?;
    }
    to.flush()
}

pub fn write_sign(to: &mut impl Write, sign: u32) -> io::Result<()> {
    to.write_all(&sign.to_le_bytes())?;
    to.flush()
}

#[derive(Debug, PartialEq)]
enum Heard {
    Samples(Vec<f32>),
    End,
    Forget,
}

/// `None` at the end, or if it makes no sense
fn read_one(from: &mut impl Read) -> Option<Heard> {
    let mut count = [0; 4];
    from.read_exact(&mut count).ok()?;
    match u32::from_le_bytes(count) {
        END => Some(Heard::End),
        FORGET => Some(Heard::Forget),
        count if count > MOST => None,
        count => {
            let mut data = vec![0; count as usize * 4];
            from.read_exact(&mut data).ok()?;
            let one = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            Some(Heard::Samples(data.chunks_exact(4).map(one).collect()))
        }
    }
}

/// What comes back, one in each line. The number is that of the sentence since the start.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Part(u64, String),
    Whole(u64, String),
    Failed(String),
}

impl Line {
    fn write(&self) -> String {
        let plain = |text: &str| text.replace(|c: char| c.is_control(), " ");
        match self {
            Self::Part(number, text) => format!("part {number} {}", plain(text)),
            Self::Whole(number, text) => format!("whole {number} {}", plain(text)),
            Self::Failed(why) => format!("failed {}", plain(why)),
        }
    }

    pub fn read(line: &str) -> Option<Self> {
        let (kind, rest) = line.split_once(' ')?;
        if kind == "failed" {
            return Some(Self::Failed(rest.to_owned()));
        }
        let (number, text) = rest.split_once(' ')?;
        let (number, text) = (number.parse().ok()?, text.to_owned());
        match kind {
            "part" => Some(Self::Part(number, text)),
            "whole" => Some(Self::Whole(number, text)),
            _ => None,
        }
    }
}

/// The lines of the other program
pub fn lines(from: impl BufRead) -> impl Iterator<Item = Line> {
    let lines = from.lines().map_while(Result::ok);
    lines.filter_map(|l| Line::read(&l))
}

/// What `byo-dictation --recognize <library> <model> <language>` does until nobody writes to it any more
pub fn serve(arguments: &[String]) {
    let mut out = io::stdout().lock();
    // Whoever started it is gone if this fails, and then there is nothing more to read either.
    let mut say = |line: Line| {
        let _ = writeln!(out, "{}", line.write()).and_then(|()| out.flush());
    };
    let [library, model, language] = arguments else {
        return say(Line::Failed(
            "--recognize needs three arguments.".to_owned(),
        ));
    };
    let recognizer = match Recognizer::open(Path::new(library), Path::new(model), language) {
        Ok(recognizer) => recognizer,
        Err(why) => return say(Line::Failed(why)),
    };
    let mut from = io::stdin().lock();
    let mut number = 0;
    let mut sentence: Option<Sentence> = None;
    let mut last = String::new();
    while let Some(heard) = read_one(&mut from) {
        match heard {
            Heard::Samples(samples) => {
                let sentence = sentence.get_or_insert_with(|| recognizer.sentence());
                sentence.accept(&samples);
                let text = sentence.text();
                if text != last {
                    last.clone_from(&text);
                    say(Line::Part(number, text));
                }
                continue;
            }
            Heard::End => {
                let text = sentence.take().map(Sentence::end).unwrap_or_default();
                say(Line::Whole(number, text));
            }
            Heard::Forget => sentence = None,
        }
        number += 1;
        last.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_there() {
        let mut data = Vec::new();
        write_samples(&mut data, &[0.5, -1.0]).unwrap();
        write_sign(&mut data, FORGET).unwrap();
        write_sign(&mut data, END).unwrap();
        // Nothing isn't the end of a sentence.
        write_samples(&mut data, &[]).unwrap();
        data.extend([1, 0, 0, 0, 7]);
        let mut from = data.as_slice();
        assert_eq!(read_one(&mut from), Some(Heard::Samples(vec![0.5, -1.0])));
        assert_eq!(read_one(&mut from), Some(Heard::Forget));
        assert_eq!(read_one(&mut from), Some(Heard::End));
        // It has ended in the middle of something.
        assert_eq!(read_one(&mut from), None);
        assert_eq!(read_one(&mut (MOST + 1).to_le_bytes().as_slice()), None);
        // As much as there can be at once
        let mut data = Vec::new();
        write_samples(&mut data, &vec![0.0; MOST as usize + 1]).unwrap();
        let mut from = data.as_slice();
        let sizes = std::iter::from_fn(|| read_one(&mut from)).map(|h| match h {
            Heard::Samples(samples) => samples.len(),
            _ => 0,
        });
        assert_eq!(sizes.sum::<usize>(), MOST as usize + 1);
    }

    #[test]
    fn what_comes_back() {
        for line in [
            Line::Part(3, "One  two".to_owned()),
            Line::Whole(0, String::new()),
            Line::Failed("No such file".to_owned()),
        ] {
            assert_eq!(Line::read(&line.write()), Some(line));
        }
        let odd = Line::Part(1, "a\nwhole 1 b".to_owned()).write();
        assert_eq!(odd, "part 1 a whole 1 b");
        assert_eq!(Line::read("part x y"), None);
        assert_eq!(lines("hello\npart 1 a\n".as_bytes()).count(), 1);
    }

    /// As a C compiler lays out what is in the header, with pointers of 8 bytes
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn it_is_as_in_the_header() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<ModelConfig>(), 144);
        assert_eq!(offset_of!(ModelConfig, kaldi), 136);
        assert_eq!(offset_of!(Config, method), 152);
        assert_eq!(offset_of!(Config, hotwords_file), 184);
        assert_eq!(offset_of!(Config, blank_penalty), 232);
        assert_eq!(size_of::<Config>(), 280);
    }
}
