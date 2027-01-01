//! What can stand for something in `platform.toml`, such as `{id}`.

use std::path::{Path, PathBuf};

use crate::data;
use crate::platforms::{Folder, Part, Platform};

/// All arguments for the app, one after the other, if it is a whole word of a command
const ARGUMENTS: &str = "{args}";

#[derive(Debug, Clone, Default)]
pub struct Words {
    all: Vec<(String, String)>,
}

/// Where a folder is on this computer
fn find(folder: &Folder, words: &Words) -> Option<PathBuf> {
    let is_folder = |path: &PathBuf| path.is_dir();
    let named = folder.variables.iter().filter_map(std::env::var_os);
    let named = named.filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(found) = named.into_iter().find(is_folder) {
        return Some(found);
    }
    let home = std::env::home_dir().unwrap_or_default();
    let usual = folder.usual.iter().flat_map(|path| {
        let path = words.fill(path);
        let path = match path.strip_prefix("~/") {
            Some(rest) => home.join(rest).display().to_string(),
            None => path,
        };
        data::matching(Path::new("/"), &path, "")
    });
    usual.map(|(path, _)| path).find(is_folder)
}

impl Words {
    /// Those that only depend on the platform, and on what it is built for
    pub fn of(platform: &Platform, target: Option<&str>) -> Self {
        let mut words = Self::default();
        let target = target.or(platform.target.as_deref());
        words.add("target", target.unwrap_or_default());
        for folder in &platform.folder {
            if let Some(path) = find(folder, &words) {
                words.add(&folder.name, path.display());
            } else if let Some(variable) = folder.variables.first() {
                // As people can write it in a command, once it is there
                words.add(&folder.name, format!("${variable}"));
            }
        }
        words
    }

    pub fn add(&mut self, name: &str, value: impl ToString) {
        self.all.push((name.to_owned(), value.to_string()));
    }

    pub fn fill(&self, text: &str) -> String {
        let all = self.all.iter();
        all.fold(text.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
    }

    /// A command of `start`, with the arguments for the app
    pub fn command(&self, line: &[Part], arguments: &[String]) -> Vec<String> {
        let mut all = Vec::new();
        for part in line {
            let parts = match part {
                Part::Word(word) => std::slice::from_ref(word),
                Part::WithArguments(_) if arguments.is_empty() => continue,
                Part::WithArguments(parts) => parts,
            };
            for word in parts {
                if word == ARGUMENTS {
                    all.extend(arguments.iter().cloned());
                } else {
                    all.push(self.fill(word));
                }
            }
        }
        all
    }
}

/// All arguments as one word for a shell: a list with commas, where those in them have a `\` before them
pub fn list(arguments: &[String]) -> Option<String> {
    let all: Vec<String> = arguments.iter().map(|a| a.replace(',', "\\,")).collect();
    let text = all.join(",");
    shlex::try_quote(&text).ok().map(|t| t.into_owned())
}

/// Whether a command passes arguments on to the app
pub fn takes_arguments(line: &[Part]) -> bool {
    line.iter().any(|part| match part {
        Part::Word(word) => word == ARGUMENTS,
        Part::WithArguments(_) => true,
    })
}
