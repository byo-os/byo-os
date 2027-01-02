//! Programs that turn text into sound, and the voices that they have: `say` of macOS, and Piper and eSpeak NG on Linux.
//! All of them work without a network. The text goes to them through a pipe, so nobody else sees it.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::language::{self, main_part};
use crate::wav::{self, Sound};
use byo_kit::component::items::Item;
use byo_kit::component::list::{Entry, all_folders, find, own_folder, place};
use byo_kit::component::program;
use byo_kit::programs;
use byo_kit::tr;

/// Words per minute at the normal rate, as these engines have it
const SAY_RATE: f64 = 175.0;
const ESPEAK_RATE: f64 = 165.0;

/// In this order, the first of them that has a language is used for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Engine {
    Piper,
    Say,
    Espeak,
    /// The platform of a phone, see `phone.rs`
    Phone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// What it is saved as, such as `piper:en_US-kristin`
    pub id: String,
    /// For people
    pub name: String,
    /// Such as `en-US`
    pub language: String,
    engine: Engine,
    /// What the engine calls it
    own: String,
}

impl Voice {
    fn new(engine: Engine, own: &str, name: &str, language: &str) -> Self {
        let start = match engine {
            Engine::Piper => "piper",
            Engine::Say => "say",
            Engine::Espeak => "espeak",
            Engine::Phone => "phone",
        };
        Self {
            // It is a line of a list, and before a `=`.
            id: format!("{start}:{own}").replace(['=', '\n'], ""),
            name: name.to_owned(),
            language: language::plain(language),
            engine,
            own: own.to_owned(),
        }
    }

    /// One that the platform has, which calls it `own`
    pub fn of_phone(own: &str, name: &str, language: &str) -> Self {
        Self::new(Engine::Phone, own, name, language)
    }

    /// What its engine calls it
    pub fn own(&self) -> &str {
        &self.own
    }

    /// The name with the language, if that isn't a part of it
    pub fn label(&self) -> String {
        let language = language::shown(&self.language);
        match self.engine {
            Engine::Say if self.own.is_empty() => self.name.clone(),
            Engine::Espeak => format!("eSpeak {}", self.name),
            _ if self.name.contains('(') => self.name.clone(),
            _ => format!("{} – {language}", self.name),
        }
    }

    /// Those that sound like a person or are known to be good come first. Some of a Mac are jokes.
    fn is_plain(&self) -> bool {
        const GOOD: [&str; 41] = [
            "Alice",
            "Alva",
            "Amelie",
            "Amira",
            "Anna",
            "Carmit",
            "Damayanti",
            "Daniel",
            "Ellen",
            "Ioana",
            "Joana",
            "Kanya",
            "Karen",
            "Kyoko",
            "Lana",
            "Laura",
            "Lekha",
            "Lesya",
            "Linh",
            "Luciana",
            "Mariska",
            "Meijia",
            "Melina",
            "Milena",
            "Moira",
            "Montse",
            "Mónica",
            "Monica",
            "Nora",
            "Paulina",
            "Rishi",
            "Samantha",
            "Sara",
            "Satu",
            "Sinji",
            "Tessa",
            "Thomas",
            "Tingting",
            "Xander",
            "Yuna",
            "Zosia",
        ];
        self.engine != Engine::Say || self.own.is_empty() || GOOD.contains(&self.own.as_str())
    }
}

/// Which voice reads a text: the one that someone wants, if it knows the language, or else the best that does
pub fn choose<'a>(voices: &'a [Voice], wanted: &str, language: &str) -> Option<&'a Voice> {
    let wanted = voices.iter().find(|v| v.id == wanted);
    let is_same = |v: &&Voice| main_part(&v.language) == main_part(language);
    if let Some(wanted) = wanted.filter(|v| language.is_empty() || is_same(v)) {
        return Some(wanted);
    }
    let system = language::system();
    // Without a country, it is that of the system, so that not everything is read with an American voice.
    let is_general = !language.contains(['-', '_']) && main_part(language) == main_part(&system);
    let language = language::plain(if language.is_empty() || is_general {
        &system
    } else {
        language
    });
    let rank = |v: &&Voice| {
        let is_here = v.language.eq_ignore_ascii_case(&language);
        // What isn't there comes first.
        (v.engine, !v.is_plain(), !is_here)
    };
    let fits = |v: &&Voice| main_part(&v.language) == main_part(&language);
    voices.iter().filter(fits).min_by_key(rank)
}

// -- Which voices there are ------------------------------------------------------

/// All of them. This asks programs, so it can take a moment.
pub fn installed() -> Vec<Voice> {
    let mut all = Vec::new();
    if cfg!(target_os = "macos") {
        let said = program("say").and_then(|say| written(Command::new(say).args(["-v", "?"])));
        all.extend(said.map(|said| of_say(&said)).unwrap_or_default());
    }
    if piper().is_some() {
        for folder in all_folders() {
            for voice in of_piper(&folder.join("voices")) {
                // That of the user counts first.
                if !all.contains(&voice) {
                    all.push(voice);
                }
            }
        }
    }
    let said = program("espeak-ng").and_then(|e| written(Command::new(e).arg("--voices")));
    all.extend(said.map(|said| of_espeak(&said)).unwrap_or_default());
    all
}

fn written(command: &mut Command) -> Option<String> {
    let done = programs::run(command, Duration::from_secs(20)).ok()?;
    Some(done.text())
}

fn piper() -> Option<PathBuf> {
    let own = place("piper/piper");
    (cfg!(target_os = "linux") && own.is_file()).then_some(own)
}

/// Lines such as `Eddy (German (Germany)) de_DE    # Hallo! Ich heiße Eddy.`
fn of_say(said: &str) -> Vec<Voice> {
    let voice = |line: &str| {
        let line = line.split_once('#').map_or(line, |(start, _)| start);
        let (name, language) = line.trim_end().rsplit_once(char::is_whitespace)?;
        let name = name.trim();
        let is_fine = !name.is_empty() && !name.starts_with('-');
        is_fine.then(|| Voice::new(Engine::Say, name, name, language))
    };
    let mut all: Vec<Voice> = said.lines().filter_map(voice).collect();
    if !all.is_empty() {
        // The one that is chosen in System Settings, which may be a good one that isn't in this list
        let own = Voice::new(Engine::Say, "", tr!("System voice"), &language::system());
        all.insert(0, own);
    }
    all
}

/// Folders such as `en_US-kristin`
fn of_piper(folder: &Path) -> Vec<Voice> {
    let entries = folder.read_dir().into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter(|e| e.path().join("voice.onnx.json").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    let voice = |own: &String| {
        let (language, name) = own.split_once('-')?;
        // The list knows how it is written.
        let entry = find(&component_id(own));
        let name = entry.map_or(name, |e| e.component.name);
        Some(Voice::new(Engine::Piper, own, name, language))
    };
    names.iter().filter_map(voice).collect()
}

/// The voices in our folder that aren't components, as someone has put them there
pub fn others() -> Vec<Item> {
    others_in(&own_folder().join("voices"))
}

fn others_in(folder: &Path) -> Vec<Item> {
    let voices = of_piper(folder).into_iter();
    let voices = voices.filter(|v| find(&component_id(&v.own)).is_none());
    let size = |own: &str| {
        let files = folder.join(own).read_dir().into_iter().flatten().flatten();
        files
            .filter_map(|f| f.metadata().ok())
            .map(|m| m.len())
            .sum::<u64>()
    };
    let item = |v: Voice| Item {
        bytes: size(&v.own),
        name: v.label(),
        id: v.own,
    };
    voices.map(item).collect()
}

/// Delete one of [`others`]. What it is a link to stays.
pub fn remove(id: &str) -> std::io::Result<()> {
    remove_in(id, &own_folder().join("voices"))
}

fn remove_in(id: &str, folder: &Path) -> std::io::Result<()> {
    if !others_in(folder).iter().any(|v| v.id == id) {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let path = folder.join(id);
    match path.symlink_metadata()?.is_symlink() {
        true => std::fs::remove_file(path),
        false => std::fs::remove_dir_all(path),
    }
}

/// What the list calls the voice in a folder of this name
fn component_id(own: &str) -> String {
    format!("voice-{}", own.replace('_', "-"))
}

/// A table with a heading: priority, language, age and gender, name, file, and others
fn of_espeak(said: &str) -> Vec<Voice> {
    let voice = |line: &str| {
        let mut parts = line.split_whitespace();
        parts.next()?.parse::<u32>().ok()?;
        let (language, _, name) = (parts.next()?, parts.next()?, parts.next()?);
        let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let is_code = language.chars().all(is_fine) && !language.starts_with('-');
        let name = name.replace('_', " ");
        is_code.then(|| Voice::new(Engine::Espeak, language, &name, language))
    };
    said.lines().filter_map(voice).collect()
}

// -- What can be installed -------------------------------------------------------

/// What to offer if nobody can read a language. It is empty where the system has voices, or if there is nothing.
pub fn needed(language: &str) -> Vec<&'static Entry> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let has_piper = matches!(std::env::consts::ARCH, "x86_64" | "aarch64");
    let ids = needed_ids(language, has_piper);
    ids.iter().filter_map(|id| find(id)).collect()
}

fn needed_ids(language: &str, has_piper: bool) -> Vec<String> {
    let language = language::plain(language).to_lowercase();
    let voices = byo_kit::component::list::all().iter();
    let voices: Vec<&str> = voices.filter(|e| e.kind == "voice").map(|e| e.id).collect();
    // The first one of a country is the best one that we know there.
    let starts = [
        format!("voice-{language}-"),
        format!("voice-{}-", main_part(&language)),
    ];
    let found = starts.iter().find_map(|start| {
        let mut voices = voices.iter();
        voices.find(|v| v.to_lowercase().starts_with(start.as_str()))
    });
    match found.filter(|_| has_piper) {
        Some(voice) => vec![(*voice).to_owned(), "piper".to_owned()],
        None => vec!["espeak-ng".to_owned()],
    }
}

// -- Making sound ----------------------------------------------------------------

/// A name for a file that nobody else has
fn new_file(folder: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    folder.join(format!("{number}.wav"))
}

/// A place for the sound of an engine that can't write into a pipe
pub fn temporary_file() -> std::io::Result<PathBuf> {
    Ok(new_file(&own_temporary()?))
}

/// A folder that only this user can look into
fn own_temporary() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let folder = std::env::temp_dir().join(format!("byo-speech-{}", std::process::id()));
    match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // It has to be ours: changing it fails otherwise.
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        }
        other => other?,
    }
    Ok(folder)
}

/// Remove what was written there, when everything ends.
pub fn clean() {
    let folder = std::env::temp_dir().join(format!("byo-speech-{}", std::process::id()));
    // Usually it was never there.
    let _ = std::fs::remove_dir_all(folder);
}

/// `file` is only for `say`.
fn command(engine: &Path, voice: &Voice, rate: f64, file: &Path) -> Command {
    let mut command = Command::new(engine);
    match voice.engine {
        Engine::Say => {
            if !voice.own.is_empty() {
                command.args(["-v", &voice.own]);
            }
            command.args(["-r", &format!("{:.0}", SAY_RATE * rate)]);
            command.arg("-o").arg(file);
            command.args(["--file-format=WAVE", "--data-format=LEI16@22050", "-f", "-"]);
        }
        Engine::Piper => {
            let model = place(Path::new("voices").join(&voice.own).join("voice.onnx"));
            command.arg("--model").arg(model);
            // How long everything is
            command.args(["--length_scale", &format!("{:.3}", 1.0 / rate)]);
            command.args(["--quiet", "--output_raw"]);
        }
        // It has no program.
        Engine::Phone => {}
        Engine::Espeak => {
            command.args(["-v", &voice.own]);
            command.args(["-s", &format!("{:.0}", ESPEAK_RATE * rate)]);
            command.args(["--stdin", "--stdout"]);
        }
    }
    command
}

/// How many samples a second a voice of Piper has, from the file next to it
fn piper_rate(voice: &Voice) -> Option<u32> {
    let path = place(Path::new("voices").join(&voice.own).join("voice.onnx.json"));
    rate_in(&std::fs::read_to_string(path).ok()?)
}

/// `"sample_rate": 22050` in a JSON file, which has only one of these
fn rate_in(json: &str) -> Option<u32> {
    let (_, rest) = json.split_once("\"sample_rate\"")?;
    let digits = rest.trim_start_matches([':', ' ', '\n', '\t']);
    let digits = digits.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok().filter(|r| (8000..=96000).contains(r))
}

/// The sound of a sentence. This takes a moment. The error is for people.
pub fn make(voice: &Voice, text: &str, rate: f64) -> Result<Sound, String> {
    let engine = match voice.engine {
        Engine::Say => program("say"),
        Engine::Piper => piper(),
        Engine::Espeak => program("espeak-ng"),
        Engine::Phone => None,
    };
    let engine = engine.ok_or(tr!("The speech engine isn’t installed anymore."))?;
    let is_say = voice.engine == Engine::Say;
    let file = match is_say {
        true => temporary_file().map_err(|e| e.to_string())?,
        false => PathBuf::new(),
    };
    let result = run(&mut command(&engine, voice, rate, &file), text);
    let result = result.and_then(|out| match is_say {
        true => std::fs::read(&file).map_err(|e| e.to_string()),
        false => Ok(out),
    });
    if is_say {
        // It may not have written one.
        let _ = std::fs::remove_file(&file);
    }
    let data = result?;
    let sound = match voice.engine {
        Engine::Piper => Some(Sound::of_raw(&data, piper_rate(voice).unwrap_or(22050))),
        Engine::Say | Engine::Espeak | Engine::Phone => wav::read(&data),
    };
    sound.ok_or_else(|| tr!("The speech engine returned no audio.").to_owned())
}

fn run(command: &mut Command, text: &str) -> Result<Vec<u8>, String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let child = command.stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| e.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        // A sentence is so short that this never waits. If it fails, the program says why.
        let _ = input.write_all(format!("{}\n", text.trim()).as_bytes());
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    tracing::error!("can't make speech: {}", errors.trim());
    let last = errors.lines().rfind(|l| !l.trim().is_empty());
    Err(last
        .unwrap_or(tr!("The speech engine quit unexpectedly."))
        .to_owned())
}

#[cfg(test)]
pub fn voices_for_tests() -> Vec<Voice> {
    vec![
        Voice::new(Engine::Say, "Anna", "Anna", &language::system()),
        Voice::new(Engine::Espeak, "de", "German", "de"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAY: &str = "Albert              en_US    # Hello! My name is Albert.
Anna                de_DE    # Hallo! Ich heiße Anna.
Eddy (German (Germany)) de_DE    # Hallo! Ich heiße Eddy.
Samantha            en_US    # Hello! My name is Samantha.
";

    const ESPEAK: &str =
        "Pty Language       Age/Gender VoiceName          File                 Other Languages
 5  af              --/M      Afrikaans          gmw/af
 2  en-gb           --/M      English_(Great_Britain) gmw/en               (en 2)
 5  de              --/M      German             gmw/de
";

    #[test]
    fn lists_of_programs() {
        let voices = of_say(SAY);
        let ids: Vec<_> = voices
            .iter()
            .map(|v| (v.id.as_str(), v.language.as_str()))
            .collect();
        assert_eq!(ids[0].0, "say:");
        assert_eq!(ids[1..3], [("say:Albert", "en-US"), ("say:Anna", "de-DE")]);
        assert_eq!(ids[3], ("say:Eddy (German (Germany))", "de-DE"));
        assert_eq!(voices[2].label(), "Anna – German (Germany)");
        assert_eq!(voices[3].label(), "Eddy (German (Germany))");
        assert!(of_say("").is_empty());
        let voices = of_espeak(ESPEAK);
        assert_eq!(voices.len(), 3);
        assert_eq!(voices[1].label(), "eSpeak English (Great Britain)");
        assert_eq!(
            (voices[2].id.as_str(), voices[2].own.as_str()),
            ("espeak:de", "de")
        );
    }

    #[test]
    fn voices_of_piper() {
        let folder = std::env::temp_dir().join(format!("byo-voices-{}", std::process::id()));
        for name in ["en_US-kristin", "half"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        std::fs::write(folder.join("en_US-kristin/voice.onnx.json"), "{}").unwrap();
        let voices = of_piper(&folder);
        // That one is a component, and this one isn't.
        std::fs::create_dir_all(folder.join("en_US-own")).unwrap();
        std::fs::write(folder.join("en_US-own/voice.onnx.json"), "{}").unwrap();
        let others = others_in(&folder);
        assert_eq!((others.len(), others[0].bytes), (1, 2));
        assert_eq!(others[0].id, "en_US-own");
        for id in ["en_US-kristin", "half", "..", ""] {
            assert!(remove_in(id, &folder).is_err(), "{id}");
        }
        remove_in("en_US-own", &folder).unwrap();
        assert!(others_in(&folder).is_empty() && folder.join("half").exists());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].label(), "Kristin (US English)");
        assert_eq!(voices[0].id, "piper:en_US-kristin");
        assert_eq!(
            rate_in("{\"audio\": {\"sample_rate\": 16000, \"q\": 1}}"),
            Some(16000)
        );
        assert_eq!(rate_in("{\"sample_rate\": \"x\"}"), None);
    }

    #[test]
    fn which_one_reads() {
        let mut voices = of_say(SAY);
        voices.remove(0);
        voices.extend(of_espeak(ESPEAK));
        let id = |wanted, language| choose(&voices, wanted, language).map(|v| v.id.as_str());
        // Not a joke, and not the one of another country if there is a better one
        assert_eq!(id("", "en_US.UTF-8"), Some("say:Samantha"));
        assert_eq!(id("", "en-GB"), Some("say:Samantha"));
        assert_eq!(id("say:Albert", "en"), Some("say:Albert"));
        // It doesn't know that language.
        assert_eq!(id("say:Albert", "de-AT"), Some("say:Anna"));
        assert_eq!(id("say:Albert", ""), Some("say:Albert"));
        assert_eq!(id("gone", "af"), Some("espeak:af"));
        assert_eq!(id("", "xx"), None);
    }

    #[test]
    fn what_to_offer() {
        assert_eq!(needed_ids("en_GB.UTF-8", true)[0], "voice-en-GB-cori");
        assert_eq!(needed_ids("en-AU", true)[0], "voice-en-US-kristin");
        assert_eq!(needed_ids("nb-NO", true)[1], "piper");
        assert_eq!(needed_ids("en-US", false), ["espeak-ng"]);
        assert_eq!(needed_ids("sw", true), ["espeak-ng"]);
    }

    #[test]
    fn commands() {
        let args = |voice: &Voice| {
            let command = command(Path::new("/x"), voice, 2.0, Path::new("/t/1.wav"));
            let args = command.get_args().map(|a| a.to_str().unwrap().to_owned());
            args.collect::<Vec<_>>().join(" ")
        };
        let say = of_say(SAY);
        let rest = "-r 350 -o /t/1.wav --file-format=WAVE --data-format=LEI16@22050 -f -";
        assert_eq!(args(&say[0]), rest);
        assert_eq!(args(&say[2]), format!("-v Anna {rest}"));
        assert_eq!(args(&of_espeak(ESPEAK)[2]), "-v de -s 330 --stdin --stdout");
        let piper = Voice::new(Engine::Piper, "en_US-kristin", "", "en_US");
        let args = args(&piper);
        assert!(
            args.contains("voices/en_US-kristin/voice.onnx --length_scale 0.500"),
            "{args}"
        );
    }
}
