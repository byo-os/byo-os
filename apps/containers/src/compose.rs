//! Starting the projects of Compose. Stopping and deleting them needs only what the engine knows, but only `docker compose` can
//! read their files.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use byo_kit::component::program;
use byo_kit::programs;
use byo_kit::{tr, tr_later};

use crate::model::{Compose, Container};

/// What `docker compose up` should do
#[derive(Debug, Clone, PartialEq)]
pub struct Up {
    /// Empty for the usual one
    pub project: String,
    pub folder: String,
    pub files: Vec<String>,
}

impl Up {
    /// Again, with what a project was started with. `None` if nobody knows that, or it isn't there any more.
    pub fn of(containers: &[Container], project: &str) -> Option<Self> {
        let of = containers.iter().filter(|c| c.project() == project);
        let mut of = of.filter_map(|c| c.compose.as_ref());
        let Compose { folder, files, .. } = of.find(|c| !c.files.is_empty())?;
        let is_there = |path: &String| {
            let path = Path::new(path);
            path.is_absolute() && path.is_file()
        };
        files.iter().all(is_there).then(|| Self {
            project: project.to_owned(),
            folder: folder.clone(),
            files: files.clone(),
        })
    }

    /// The first time
    pub fn file(path: &str) -> Self {
        Self {
            project: String::new(),
            folder: String::new(),
            files: vec![path.to_owned()],
        }
    }

    /// What to call it
    pub fn name(&self) -> String {
        if !self.project.is_empty() {
            return self.project.clone();
        }
        let file = Path::new(self.files.first().map_or("", String::as_str));
        let folder = file.parent().and_then(Path::file_name);
        // Translators: Docker Compose, which isn’t translated
        folder.map_or(tr!("Compose").into(), |f| f.to_string_lossy().into_owned())
    }

    fn words(&self) -> Vec<String> {
        // With `=`, nothing in them can be another option.
        let mut words = Vec::new();
        if !self.project.is_empty() {
            words.push(format!("--project-name={}", self.project));
        }
        if !self.folder.is_empty() {
            words.push(format!("--project-directory={}", self.folder));
        }
        words.extend(self.files.iter().map(|f| format!("--file={f}")));
        words.extend(["up", "--detach"].map(str::to_owned));
        words
    }

    /// `host` is the engine, as `DOCKER_HOST`.
    pub fn command(&self, tool: &Tool, host: &str) -> Command {
        let mut command = Command::new(&tool.0);
        command
            .args(tool.1)
            .args(self.words())
            .env("DOCKER_HOST", host)
            // It would count more.
            .env_remove("DOCKER_CONTEXT");
        // What is in the files may be meant from there.
        let folder = Path::new(&self.folder);
        if folder.is_absolute() && folder.is_dir() {
            command.current_dir(folder);
        }
        command
    }
}

/// A program, and what comes before the arguments of Compose
#[derive(Debug, Clone)]
pub struct Tool(PathBuf, &'static [&'static str]);

/// Whichever is installed. This asks them, so it takes a moment.
pub fn find() -> Option<Tool> {
    let docker = program("docker").map(|p| Tool(p, &["compose"]));
    let docker = docker.filter(|tool| {
        let mut command = Command::new(&tool.0);
        let done = programs::run(
            command.args(["compose", "version"]),
            Duration::from_secs(20),
        );
        done.is_ok_and(|d| d.is_right())
    });
    docker.or_else(|| program("docker-compose").map(|p| Tool(p, &[])))
}

pub const MISSING: &str =
    tr_later!("Install the package “docker-compose” to use Compose projects.");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::container;

    #[test]
    fn starting_a_project() {
        let file = std::env::temp_dir().join(format!("byo-compose-{}.yaml", std::process::id()));
        std::fs::write(&file, "services:").unwrap();
        let path = file.to_str().unwrap().to_owned();
        let mut one = container("web", "shop");
        assert_eq!(Up::of(&[one.clone()], "shop"), None);
        let compose = one.compose.as_mut().unwrap();
        compose.files = vec![path.clone()];
        compose.folder = "/srv/--x".into();
        let up = Up::of(&[one.clone()], "shop").unwrap();
        let words = [
            "--project-name=shop".to_owned(),
            "--project-directory=/srv/--x".to_owned(),
            format!("--file={path}"),
            "up".to_owned(),
            "--detach".to_owned(),
        ];
        assert_eq!(up.words(), words);
        std::fs::remove_file(&file).unwrap();
        // Its file is gone.
        assert_eq!(Up::of(&[one], "shop"), None);
        assert_eq!(Up::file("/srv/shop/compose.yaml").name(), "shop");
    }
}
