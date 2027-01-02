//! The voices of a phone, which has no programs that read. The platform makes the sound, in `native-task` objects, see “Tasks”
//! in `platforms/WIDGETS.md`.

use std::collections::HashMap;
use std::path::PathBuf;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;
use byo_kit::{objects, tr};

use crate::engine::{self, Voice};
use crate::wav::{self, Sound, at_pace};

enum Task {
    Voices,
    Make {
        run: u64,
        index: usize,
        rate: f64,
        file: PathBuf,
    },
}

/// What came of one
pub enum Done {
    Voices(Vec<Voice>),
    Made(u64, usize, Result<Sound, String>),
}

pub struct Phone {
    out: SharedOut,
    /// What the platform is doing, by the names of the objects
    tasks: HashMap<String, Task>,
    next: u64,
}

impl Phone {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            tasks: HashMap::new(),
            next: 0,
        }
    }

    fn begin(&mut self, task: Task, props: &[Prop]) {
        self.next += 1;
        let id = format!("task-{}", self.next);
        self.out.batch(|em| em.upsert("native-task", &id, props));
        self.tasks.insert(id, task);
    }

    pub fn look(&mut self) {
        self.begin(Task::Voices, &[val("task", "voices")]);
    }

    /// The error is for people.
    pub fn make(
        &mut self,
        run: u64,
        index: usize,
        voice: &Voice,
        text: &str,
        rate: f64,
    ) -> Result<(), String> {
        let file = engine::temporary_file().map_err(|e| e.to_string())?;
        let props = [
            val("task", "speech"),
            val("voice", voice.own()),
            val("language", &*voice.language),
            val("path", file.to_string_lossy()),
            val("text", text),
        ];
        let task = Task::Make {
            run,
            index,
            rate,
            file: file.clone(),
        };
        self.begin(task, &props);
        Ok(())
    }

    /// Nobody needs what is being made any more.
    pub fn stop(&mut self) {
        let is_sound = |_: &String, task: &mut Task| matches!(task, Task::Make { .. });
        let ended: Vec<(String, Task)> = self.tasks.extract_if(is_sound).collect();
        for (id, task) in ended {
            self.out.batch(|em| em.destroy("native-task", &id));
            remove(&task);
        }
    }

    /// What is an answer of the platform is taken out of `commands`.
    pub fn hear(&mut self, commands: &mut Vec<Command>) -> Vec<Done> {
        let mut done = Vec::new();
        commands.retain(|command| {
            let Command::Event {
                kind,
                seq,
                id,
                props,
            } = command
            else {
                return true;
            };
            if kind.as_str() != "done" {
                return true;
            }
            let handled = [val("handled", "true")];
            self.out.batch(|em| em.ack("done", *seq, &handled));
            let id = objects::local(id);
            if let Some(task) = self.tasks.remove(id) {
                self.out.batch(|em| em.destroy("native-task", id));
                done.push(finish(&task, props));
                remove(&task);
            }
            false
        });
        done
    }
}

fn remove(task: &Task) {
    if let Task::Make { file, .. } = task {
        // It may not have got that far.
        let _ = std::fs::remove_file(file);
    }
}

fn finish(task: &Task, props: &[Prop]) -> Done {
    match task {
        Task::Voices => Done::Voices(voices(get(props, "voices").unwrap_or_default())),
        Task::Make {
            run,
            index,
            rate,
            file,
        } => {
            let failed = get(props, "error").map(str::to_owned);
            let sound = match failed {
                Some(why) => {
                    tracing::error!("can't make speech: {why}");
                    None
                }
                None => std::fs::read(file).ok().and_then(|data| wav::read(&data)),
            };
            let sound = sound.map(|sound| Sound {
                samples: at_pace(&sound.samples, sound.rate, *rate),
                ..sound
            });
            let none = || tr!("The speech engine returned no audio.").to_owned();
            Done::Made(*run, *index, sound.ok_or_else(none))
        }
    }
}

/// A line for each, with what the platform calls it, its name for people and its language, and tabs between them. Some platforms
/// have no names, so those of a language get numbers. The best ones come first.
fn voices(lines: &str) -> Vec<Voice> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let voice = |line: &str| {
        let mut parts = line.split('\t');
        let (own, name, language) = (parts.next()?, parts.next()?, parts.next()?);
        if own.is_empty() || language.is_empty() {
            return None;
        }
        let count = counts.entry(language.to_owned()).or_default();
        *count += 1;
        let number = *count;
        let name = match name {
            // Translators: One of several voices of the phone that read text aloud. They have no names.
            "" => tr!("Voice {number}", number),
            name => name.to_owned(),
        };
        Some(Voice::of_phone(own, &name, language))
    };
    lines.lines().filter_map(voice).collect()
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo_kit::out::test_out;

    use super::*;

    /// As the platform writes it: 100 samples of silence, and one that isn't
    fn file() -> Vec<u8> {
        let samples: Vec<u8> = [0_i16; 100]
            .into_iter()
            .chain([16384])
            .flat_map(i16::to_le_bytes)
            .collect();
        let mut data = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        data.extend(16_u32.to_le_bytes());
        data.extend([1, 0, 1, 0]);
        data.extend(22050_u32.to_le_bytes());
        data.extend(44100_u32.to_le_bytes());
        data.extend([2, 0, 16, 0]);
        data.extend(b"data");
        data.extend((samples.len() as u32).to_le_bytes());
        data.extend(samples);
        data
    }

    #[test]
    fn the_phone_reads() {
        let (out, take) = test_out();
        let mut phone = Phone::new(out);
        phone.look();
        assert!(take().contains("+native-task task-1 task=voices"));
        let mut commands =
            parse("!done 0 speech:task-1 voices=\"a\\tAna\\ten-US\\nb\\t\\tde-DE\" +setting x")
                .unwrap();
        let done = phone.hear(&mut commands);
        let [Done::Voices(voices)] = &done[..] else {
            panic!("no voices");
        };
        assert_eq!(voices[0].id, "phone:a");
        assert_eq!(voices[1].name, "Voice 1");
        // What isn't for it stays.
        assert_eq!(commands.len(), 1);
        let said = take();
        assert!(
            said.contains("!ack done 0") && said.contains("-native-task task-1"),
            "{said}"
        );

        phone.make(3, 1, &voices[0], "Hello", 1.0).unwrap();
        let said = take();
        assert!(
            said.contains("voice=a") && said.contains("text=Hello"),
            "{said}"
        );
        let path = said.split("path=").nth(1).unwrap();
        let path = path
            .split_whitespace()
            .next()
            .unwrap()
            .trim_matches('"')
            .to_owned();
        std::fs::write(&path, file()).unwrap();
        let done = phone.hear(&mut parse("!done 1 speech:task-2").unwrap());
        let [Done::Made(3, 1, Ok(sound))] = &done[..] else {
            panic!("no sound");
        };
        assert_eq!((sound.rate, sound.samples.len()), (22050, 101));
        assert!(!std::path::Path::new(&path).exists());

        phone.make(4, 0, &voices[0], "Hello", 1.0).unwrap();
        phone.stop();
        assert!(take().contains("-native-task task-3"));
        assert!(
            phone
                .hear(&mut parse("!done 2 speech:task-3").unwrap())
                .is_empty()
        );
    }
}
