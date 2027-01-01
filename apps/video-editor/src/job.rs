//! Making the file, in a thread of its own.

use std::path::{Path, PathBuf};

use crate::export::{Options, Plan, is_hardware, plan};
use crate::media::Library;
use crate::project::Project;
use crate::tools::{self, Abilities, Control, Failure};
use byo_kit::tr;

/// All that it takes, as it was when someone has asked for it
pub struct Job {
    pub project: Project,
    pub library: Library,
    pub options: Options,
    pub abilities: Abilities,
    pub to: PathBuf,
}

/// Whether two paths are the same file, whatever they are called
fn is_same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    a == b || real(a).is_some_and(|a| Some(a) == real(b))
}

impl Job {
    /// Why it can't begin, if so
    pub fn check(&self) -> Result<(), String> {
        let paths = self.project.paths();
        if let Some(path) = paths.iter().find(|p| !p.is_file()) {
            let name = crate::media::name_of(path);
            return Err(tr!("“{name}” no longer exists.", name));
        }
        if paths.iter().any(|p| is_same(p, &self.to)) {
            return Err(tr!("This file is used in the project. Choose another name.").into());
        }
        if self.options.encoders(&self.abilities).is_empty() {
            let codec = self.options.codec.name();
            return Err(format!(
                "{} {}",
                tr!("This version of ffmpeg can’t encode {codec} video.", codec),
                tools::less()
            ));
        }
        Ok(())
    }

    /// Do it. `tell` gets how much is done, from 0 to 1. The file has its name only once it is complete.
    pub fn run(&self, control: &Control, tell: &mut dyn FnMut(f64)) -> Result<(), Failure> {
        self.check().map_err(Failure::Error)?;
        let name = self.to.file_name().unwrap_or_default().to_string_lossy();
        let part = format!(".{name}.{}.part", std::process::id());
        let part = self.to.with_file_name(part);
        let mut result = Err(Failure::Error(
            tr!("No suitable encoder is available.").to_owned(),
        ));
        for encoder in self.options.encoders(&self.abilities) {
            let plan = plan(
                &self.project,
                &self.library,
                &self.options,
                encoder,
                &self.abilities,
                &part,
            );
            result = plan.map_err(Failure::Error).and_then(|plan| {
                let result = follow(&plan, control, tell);
                for file in &plan.leftovers {
                    let _ = std::fs::remove_file(file);
                }
                result
            });
            match &result {
                // Not every computer has the hardware that its `ffmpeg` knows about.
                Err(Failure::Error(e)) if is_hardware(encoder) => {
                    tracing::info!("{encoder} doesn't work here: {e}");
                }
                _ => break,
            }
        }
        let result = result.and_then(|()| {
            let failed = |e: std::io::Error| {
                Failure::Error(tr!("The file can’t be written: {error}", error = e))
            };
            std::fs::rename(&part, &self.to).map_err(failed)
        });
        result.inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })
    }
}

fn follow(plan: &Plan, control: &Control, tell: &mut dyn FnMut(f64)) -> Result<(), Failure> {
    for (path, content) in &plan.files {
        let failed = |e: std::io::Error| {
            Failure::Error(tr!("The file can’t be written: {error}", error = e))
        };
        std::fs::write(path, content).map_err(failed)?;
    }
    let mut before = 0.0;
    for step in &plan.steps {
        let length = step.length.seconds().max(0.001);
        tools::run(&step.args, control, &mut |time| {
            tell(before + step.share * (time.seconds() / length).min(1.0));
        })?;
        before += step.share;
        tell(before);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::Preset;
    use crate::project::tests::two;

    fn job(to: &Path) -> Job {
        let (project, library) = two();
        Job {
            project,
            library,
            options: Options::of(Preset::Good, true),
            abilities: Abilities::default(),
            to: to.to_owned(),
        }
    }

    #[test]
    fn what_can_not_work() {
        let mut job = job(Path::new("/out/a.mp4"));
        assert!(job.check().unwrap_err().contains("no longer exists"));
        // These are files that there are.
        let own = std::env::current_exe().unwrap();
        for clip in &mut job.project.clips {
            clip.path.clone_from(&own);
        }
        assert!(job.check().unwrap_err().contains("h264"));
        job.abilities.encoders.insert("libx264".to_owned());
        assert_eq!(job.check(), Ok(()));
        job.to = own
            .parent()
            .unwrap()
            .join(".")
            .join(own.file_name().unwrap());
        assert!(job.check().unwrap_err().contains("another name"));
        let result = job.run(&Control::default(), &mut |_| ());
        assert!(matches!(result, Err(Failure::Error(_))));
        assert!(own.is_file(), "nothing has happened to it");
    }
}
