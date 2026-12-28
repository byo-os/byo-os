//! What is asked of other computers in between. It can take long, so each of these has a thread.

use std::path::{Path, PathBuf};

use crate::connection::{self, Helper, Line, output};
use crate::entries::{App, Listed};
use crate::install::{self, Agreed, Outcome, There};
use crate::making::Here;
use crate::sftp::Trouble;
use crate::ssh;
use crate::work::{Step, Stop, Work};

/// No icon is larger.
const LARGEST_ICON: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub enum Task {
    /// Find the app there that opens a file.
    Opener(String),
    /// End an app that nobody shows any more.
    Stop(String),
    /// See again which apps there are.
    Apps,
    /// Put the helper there.
    Install { agreed: Agreed, stop: Stop },
    /// Get the icon of an app, to this file.
    Icon { app: App, to: PathBuf },
}

pub enum Done {
    Opener(String, Option<App>),
    Apps(Helper),
    Installed(Outcome),
    Icon(App),
    Nothing,
}

impl Task {
    /// `tell` hears how far it is with the helper.
    pub fn run(self, line: &Line, tell: &dyn Fn(Step)) -> Done {
        let helper = |words: &[&str]| {
            let line_there = ssh::helper(words);
            output(ssh::run(&line.address, &line.control, &line_there))
        };
        match self {
            Self::Opener(path) => {
                let app = helper(&["opener", &path]).and_then(|t| Listed::read(&t));
                let app = app.and_then(|l| l.apps.into_iter().next());
                Done::Opener(path, app)
            }
            Self::Stop(token) => {
                helper(&["stop", &token]);
                Done::Nothing
            }
            Self::Apps => Done::Apps(connection::apps(&line.address, &line.control)),
            Self::Install { agreed, stop } => Done::Installed(put_helper(line, agreed, stop, tell)),
            Self::Icon { app, to } => match icon(line, &app.icon_file, &to) {
                Ok(()) => Done::Icon(app),
                Err(e) => {
                    tracing::info!("no icon for {}: {e:?}", app.id);
                    Done::Nothing
                }
            },
        }
    }
}

fn icon(line: &Line, from: &str, to: &Path) -> Result<(), Trouble> {
    let sftp = line.sftp.as_ref().ok_or(Trouble::Offline)?;
    let mut data = Vec::new();
    let mut count = 0;
    sftp.read(from, &mut data, &mut |bytes| {
        count += bytes as usize;
        count <= LARGEST_ICON
    })?;
    Ok(byo_kit::files::store(to, &data)?)
}

/// Put the helper there, see `install.rs`.
fn put_helper(line: &Line, agreed: Agreed, stop: Stop, tell: &dyn Fn(Step)) -> Outcome {
    let here = match Here::new() {
        Ok(here) => here,
        Err(e) => return Outcome::Failed(format!("{e}."), String::new()),
    };
    let run = |script: &str| ssh::run(&line.address, &line.control, script);
    let work = Work::new(stop, tell);
    let there = There {
        run: &run,
        work: &work,
    };
    install::install(&here, &there, agreed)
}
