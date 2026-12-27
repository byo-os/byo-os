//! Downloading the dictionaries, which the script of `byo-conversion` does.

use std::process::Command;

use byo_kit::component::{Job, What};

use crate::service::Progress;

const SCRIPT: &str = include_str!("../../../libs/conversion/fetch.sh");

/// Start the download. `tell` hears how far it is, and `end` whether it worked. If it is stopped, it removes what is there.
pub fn start(
    tell: impl Fn(Progress) + Send + 'static,
    end: impl FnOnce(Result<(), String>) + Send + 'static,
) -> std::io::Result<Job> {
    let mut command = Command::new("sh");
    // It is next to this program, which doesn't have to be in the `PATH`.
    let build = std::env::current_exe()?.with_file_name("byo-conversion-build");
    if build.exists() {
        command.env("BYO_CONVERSION_BUILD", build);
    }
    let mut end = Some(end);
    Job::start(command.args(["-c", SCRIPT]), move |what| match what {
        What::At(done, total) => tell(Progress { done, total }),
        What::Does(_) | What::Percent(_) => {}
        What::Ended(result) => {
            if let Some(end) = end.take() {
                end(result);
            }
        }
    })
}
