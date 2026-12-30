use std::path::PathBuf;
use std::process::ExitStatus;

pub enum Output {
    Data(Vec<u8>),
    /// `None` if it can't be known
    Ended(Option<ExitStatus>),
}

/// What to run. Without a command, it is the shell of this person, or the one that is set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Program {
    pub command: Vec<String>,
    pub folder: Option<PathBuf>,
    /// Not a program of ours, but the console of one that runs already
    pub console: Option<Console>,
    /// Or a shell on another device
    pub there: Option<There>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Console {
    pub process: String,
    /// The `application` that it is, and what that is called
    pub app: String,
    pub name: String,
}

/// A device to have a shell on
#[derive(Debug, Clone, PartialEq)]
pub struct There {
    pub id: String,
    pub name: String,
    /// The names of its symbol
    pub icon: &'static str,
}
