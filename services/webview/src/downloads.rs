//! What is being downloaded, as `task` objects, with a `notification` at the end.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo_kit::out::{flag, val};
use byo_kit::page::Page;

use crate::address;
use crate::record;
use crate::wire::Value;

struct Download {
    url: String,
    path: PathBuf,
    since: Instant,
    is_shown: bool,
    status: String,
    /// It has ended, and no window was there any more to see that.
    is_news: bool,
}

/// Something that has to be done besides showing it
#[derive(Debug)]
pub enum Wish {
    /// For the engine
    Tell(&'static str, Value),
    /// Open this with the app for it
    Open(PathBuf),
}

pub struct Downloads {
    all: HashMap<u64, Download>,
    /// What the IDs of objects begin with
    prefix: String,
    /// Which app says so
    app: String,
    app_id: String,
    /// Whether there is a window
    pub is_seen: bool,
}

impl Downloads {
    pub fn new(prefix: &str, app: &str, app_id: &str) -> Self {
        Self {
            all: HashMap::new(),
            prefix: prefix.to_owned(),
            app: app.to_owned(),
            app_id: app_id.to_owned(),
            is_seen: true,
        }
    }

    /// Whether one isn't done, or was done without a window, and what says so is still there
    pub fn are_needed(&self) -> bool {
        let is_needed =
            |d: &Download| d.is_news || matches!(d.status.as_str(), "InProgress" | "Paused");
        self.all.values().any(is_needed)
    }

    /// The engine has ended, and with it all that wasn't done.
    pub fn clear(&mut self, page: &mut Page) {
        for id in self.all.keys().copied().collect::<Vec<_>>() {
            self.forget(id, page);
        }
    }

    /// One is new, or further than before.
    pub fn update(&mut self, state: &Value, page: &mut Page) -> Option<Wish> {
        let id = state.get("id").id();
        let path = PathBuf::from(state.get("destination").text());
        let status = state.get("status").text();
        let new = || Download {
            url: state.get("url").text(),
            path: path.clone(),
            since: Instant::now(),
            is_shown: false,
            status: String::new(),
            is_news: false,
        };
        let download = self.all.entry(id).or_insert_with(new);
        download.path = path;
        let is_other = download.status != status;
        download.status.clone_from(&status);
        if is_other {
            let has_ended = matches!(status.as_str(), "Completed" | "Failed");
            download.is_news = has_ended && !self.is_seen;
        }
        // Those that are over at once aren't worth showing.
        let is_long = download.since.elapsed() > Duration::from_millis(700)
            || status == "Paused"
            || status == "Failed";
        let is_new = !download.is_shown && is_long;
        download.is_shown |= is_long && status != "Completed";
        let name = download.path.file_name();
        let name = name
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let site = address::site(&download.url).to_owned();
        let prefix = &self.prefix;
        let task = format!("{prefix}load-{id}");
        match status.as_str() {
            "Completed" => {
                if download.is_shown {
                    page.remove("task", &task);
                }
                let props = [
                    val("app", self.app.as_str()),
                    val("app-id", self.app_id.as_str()),
                    val("summary", name),
                    val("body", format!("Downloaded from {site}")),
                    flag("default"),
                ];
                page.put_with(
                    "notification",
                    &format!("{prefix}done-{id}"),
                    &props,
                    |page| {
                        let open = [val("label", "Open")];
                        page.put("action", &format!("{prefix}view-{id}"), &open);
                        let show = [val("label", "Show in Files")];
                        page.put("action", &format!("{prefix}where-{id}"), &show);
                    },
                );
                tracing::info!("downloaded {}", download.path.display());
            }
            "Canceled" => {
                self.forget(id, page);
                return Some(Wish::Tell("remove_inactive_download", record! { id: id }));
            }
            _ if download.is_shown => {
                let is_failed = status == "Failed";
                let note = match is_failed {
                    true => state.get("error").text(),
                    false => format!("From {site}"),
                };
                let now = match status.as_str() {
                    "Failed" => "failed",
                    "Paused" => "paused",
                    _ => "running",
                };
                let mut props = vec![
                    val("title", name),
                    val("status", note),
                    val("app-id", self.app_id.as_str()),
                    val("icon", "sf:arrow.down.circle fd:folder-download"),
                    val("unit", "bytes"),
                    val("done", state.get("downloaded_size").id().to_string()),
                    val("state", now),
                ];
                if state.get("total_size").exists() {
                    props.push(val("total", state.get("total_size").id().to_string()));
                }
                if !is_failed {
                    let can = match state.get("can_resume").flag() {
                        true => "pause cancel",
                        false => "cancel",
                    };
                    props.push(val("can", can));
                }
                match is_new || is_other {
                    true => page.put("task", &task, &props),
                    false => page.patch("task", &task, &props),
                }
            }
            _ => {}
        }
        None
    }

    pub fn forget(&mut self, id: u64, page: &mut Page) {
        let Some(old) = self.all.remove(&id) else {
            return;
        };
        let prefix = &self.prefix;
        if old.is_shown && old.status != "Completed" {
            page.remove("task", &format!("{prefix}load-{id}"));
        }
        if old.status == "Completed" {
            page.remove("notification", &format!("{prefix}done-{id}"));
        }
    }

    /// An event for one of the objects. `name` is the part of its ID between the prefix and the number.
    pub fn event(&mut self, name: &str, id: u64, kind: &str, page: &mut Page) -> Vec<Wish> {
        let Some(path) = self.all.get(&id).map(|d| d.path.clone()) else {
            return Vec::new();
        };
        let tell = |message| Wish::Tell(message, record! { id: id });
        let mut wishes = Vec::new();
        match (name, kind) {
            ("load", "pause") => wishes.push(tell("pause_download")),
            ("load", "resume") => wishes.push(tell("resume_download")),
            ("load", "cancel") => wishes.push(tell("cancel_download")),
            ("load", "close") => wishes.push(tell("remove_inactive_download")),
            ("done" | "view", "activate") => wishes.push(Wish::Open(path)),
            ("where", "activate") => {
                let folder = path.parent().unwrap_or(Path::new("/"));
                wishes.push(Wish::Open(folder.to_owned()));
            }
            _ => {}
        }
        // What is done needs no memory any more.
        if name != "load" {
            wishes.push(tell("remove_inactive_download"));
            self.forget(id, page);
        }
        wishes
    }
}
