//! “Default apps”: which app opens what. `byo-apps` knows that, and writes it into `mimeapps.list`,
//! which other programs read, too.

use std::collections::{BTreeMap, HashMap};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::parts::{app_icon, button, card, row, select_with_icons};

struct Kind {
    name: &'static str,
    label: &'static str,
    /// What stands for all of it
    main: &'static str,
    /// What an app gets as well, if it says that it can open it. With a slash at the end, it is all of these.
    more: &'static [&'static str],
}

const fn kind(
    name: &'static str,
    label: &'static str,
    main: &'static str,
    more: &'static [&'static str],
) -> Kind {
    Kind {
        name,
        label,
        main,
        more,
    }
}

const COUNT: usize = 10;

static KINDS: [Kind; COUNT] = [
    kind(
        "web",
        tr_later!("Web browser"),
        "x-scheme-handler/https",
        &[
            "x-scheme-handler/http",
            "text/html",
            "application/xhtml+xml",
        ],
    ),
    kind("mail", tr_later!("Email"), "x-scheme-handler/mailto", &[]),
    kind(
        "calendar",
        tr_later!("Calendar"),
        "text/calendar",
        &["x-scheme-handler/webcal"],
    ),
    kind("pictures", tr_later!("Images"), "image/png", &["image/"]),
    kind("music", tr_later!("Music"), "audio/mpeg", &["audio/"]),
    kind("videos", tr_later!("Videos"), "video/mp4", &["video/"]),
    kind(
        "documents",
        tr_later!("PDF documents"),
        "application/pdf",
        &[],
    ),
    kind(
        "text",
        tr_later!("Text files"),
        "text/plain",
        &[
            "text/markdown",
            "text/x-log",
            "text/css",
            "text/csv",
            "application/json",
            "application/xml",
            "application/toml",
            "application/yaml",
        ],
    ),
    kind("folders", tr_later!("Folders"), "inode/directory", &[]),
    kind(
        "archives",
        tr_later!("Archives"),
        "application/zip",
        &[
            "application/x-7z-compressed",
            "application/vnd.rar",
            "application/x-rar",
            "application/x-tar",
            "application/x-compressed-tar",
            "application/x-bzip-compressed-tar",
            "application/x-bzip2-compressed-tar",
            "application/x-xz-compressed-tar",
            "application/x-zstd-compressed-tar",
            "application/gzip",
            "application/x-bzip2",
            "application/x-xz",
            "application/zstd",
        ],
    ),
];

/// The types to change for an app that says it opens `types`
fn types_for<'a>(kind: &'a Kind, types: &'a str) -> Vec<&'a str> {
    let is_more = |t: &str| {
        let mut more = kind.more.iter();
        more.any(|m| *m == t || (m.ends_with('/') && t.starts_with(m)))
    };
    let more = types.split_whitespace();
    let more = more.filter(|t| *t != kind.main && is_more(t));
    std::iter::once(kind.main).chain(more).collect()
}

#[derive(Default)]
pub struct Defaults {
    /// Names of apps, and what they can open, by the IDs of their objects
    apps: BTreeMap<String, (String, String)>,
    opener: Option<String>,
    /// Who can open what, the best first, in the order of [`KINDS`]
    found: [Vec<String>; COUNT],
    /// What didn't work
    failed: [bool; COUNT],
    /// Requests that aren't answered yet: their numbers, and which kind they are about
    asked: HashMap<u64, usize>,
    changing: HashMap<u64, usize>,
    next: u64,
    /// It has to ask again.
    is_old: bool,
}

pub const OBSERVED: [&str; 2] = ["application", "opener"];

impl Defaults {
    /// An app or the opener has changed.
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => {
                self.opener = None;
                self.found = Default::default();
                // Nobody answers these any more.
                self.asked.clear();
                self.changing.clear();
            }
            Command::Upsert { id, props, .. } => {
                let get = |name| get(&props, name).unwrap_or_default().to_owned();
                self.apps
                    .insert(id.to_string(), (get("name"), get("types")));
            }
            Command::Patch { id, props, .. } => {
                // Most of the time, it only says whether it runs.
                let (name, types) = (get(&props, "name"), get(&props, "types"));
                let Some(app) = self.apps.get_mut(&*id) else {
                    return;
                };
                if name.is_none() && types.is_none() {
                    return;
                }
                app.0 = name.map_or_else(|| app.0.clone(), str::to_owned);
                app.1 = types.map_or_else(|| app.1.clone(), str::to_owned);
            }
            Command::Destroy { id, .. } => drop(self.apps.remove(&*id)),
            _ => return,
        }
        self.is_old = true;
    }

    /// Someone looks at it now. Others can have changed it, too.
    pub fn enter(&mut self) {
        self.is_old = true;
        self.failed = Default::default();
    }

    /// Ask what there is, if that isn't known any more.
    pub fn refresh(&mut self, out: &SharedOut) {
        let Some(opener) = &self.opener else {
            return;
        };
        if !self.is_old || !self.asked.is_empty() || !self.changing.is_empty() {
            return;
        }
        self.is_old = false;
        let first = self.next;
        self.next += COUNT as u64;
        self.asked = (first..).zip(0..COUNT).collect();
        out.batch(|em| {
            let mut all = (first..).zip(&KINDS);
            all.try_for_each(|(seq, k)| em.request("apps", seq, opener, &[val("type", k.main)]))
        });
    }

    pub fn can_open(&self) -> bool {
        self.opener.is_some()
    }

    /// Show a website.
    pub fn open(&mut self, url: &str, out: &SharedOut) {
        self.open_with(&[val("url", url)], out);
    }

    pub fn open_with(&mut self, wish: &[Prop], out: &SharedOut) {
        if let Some(opener) = &self.opener {
            out.batch(|em| em.request("open", self.next, opener, wish));
            self.next += 1;
        }
    }

    /// `.apps` and `.set-default`
    pub fn answer(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        let has_failed = get(props, "error").is_some();
        match kind {
            "apps" => {
                if let Some(i) = self.asked.remove(&seq).filter(|_| !has_failed) {
                    let all = get(props, "apps").unwrap_or_default().split_whitespace();
                    self.found[i] = all.map(str::to_owned).collect();
                }
            }
            _ => {
                if let Some(i) = self.changing.remove(&seq) {
                    self.failed[i] |= has_failed;
                    self.is_old = true;
                }
            }
        }
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let place = |name: &str| KINDS.iter().position(|k| k.name == name);
        match kind {
            "change" => {
                let Some(i) = id.strip_prefix("default-").and_then(place) else {
                    return false;
                };
                self.choose(i, get(props, "value").unwrap_or_default(), out);
            }
            "press" => {
                // Those on the page of an app have its name as well.
                let rest = id.strip_prefix("make-default-");
                let Some((name, app)) = rest.and_then(|rest| rest.split_once("--")) else {
                    return false;
                };
                if let (Some(i), Some(app)) = (place(name), self.id_of(app)) {
                    self.choose(i, &app, out);
                }
            }
            _ => return false,
        }
        true
    }

    /// The whole ID of an app
    fn id_of(&self, name: &str) -> Option<String> {
        let mut ids = self.apps.keys();
        ids.find(|id| local(id) == name).cloned()
    }

    /// Have an app open one of [`KINDS`].
    fn choose(&mut self, i: usize, app: &str, out: &SharedOut) {
        let (Some(opener), Some((_, types))) = (&self.opener, self.apps.get(app)) else {
            return;
        };
        let types = types_for(&KINDS[i], types);
        let first = self.next;
        self.next += types.len() as u64;
        self.changing.extend((first..self.next).map(|seq| (seq, i)));
        self.failed[i] = false;
        out.batch(|em| {
            (first..).zip(&types).try_for_each(|(seq, t)| {
                let props = [val("type", *t), val("app", app)];
                em.request("set-default", seq, opener, &props)
            })
        });
        // It is shown at once.
        let found = &mut self.found[i];
        if let Some(at) = found.iter().position(|a| a == app) {
            found[..=at].rotate_right(1);
        }
    }

    /// Those that can open one of [`KINDS`], and what they are called. The first is the default one.
    fn openers(&self, i: usize) -> Vec<(&str, &str)> {
        let apps = self.found[i].iter();
        let apps = apps.filter_map(|id| Some((id.as_str(), self.apps.get(id)?.0.as_str())));
        apps.collect()
    }

    /// Whether an app can be the default one for anything
    pub fn knows(&self, app: &str) -> bool {
        self.found.iter().flatten().any(|id| local(id) == app)
    }

    /// What a single app is the default one for, or could be
    pub fn draw_app(&self, app: &str, page: &mut Page) {
        let all = KINDS.iter().enumerate().filter_map(|(i, kind)| {
            let openers = self.openers(i);
            let at = openers.iter().position(|(id, _)| local(id) == app)?;
            Some((i, kind, at == 0))
        });
        let all: Vec<_> = all.collect();
        if all.is_empty() {
            return;
        }
        card("app-defaults", tr!("Default app for"), page, |page| {
            for (i, kind, is_default) in all {
                let note = self.trouble(i);
                let id = format!("app-default-{}", kind.name);
                row(
                    &format!("{id}-r"),
                    tr_now!(kind.label),
                    note,
                    page,
                    |page| {
                        if is_default {
                            return page.text(&id, tr!("Default"), "text-sm text-fg-muted");
                        }
                        let id = format!("make-default-{}--{app}", kind.name);
                        button(&id, tr!("Set as Default"), "default", page);
                    },
                );
            }
        });
    }

    fn trouble(&self, i: usize) -> &'static str {
        match self.failed[i] {
            true => tr!("The default app couldn’t be changed"),
            false => "",
        }
    }

    pub fn draw(&self, page: &mut Page) {
        if self.opener.is_none() {
            let text = tr!("Apps can’t be listed because byo-apps isn’t running");
            return page.text("nobody", text, "text-sm text-fg-muted");
        }
        let known = KINDS.iter().enumerate().filter_map(|(i, kind)| {
            let apps = self.openers(i);
            (!apps.is_empty()).then_some((i, kind, apps))
        });
        let known: Vec<_> = known.collect();
        if known.is_empty() {
            return;
        }
        card("defaults", "", page, |page| {
            for (i, kind, apps) in known {
                let first = apps[0].0;
                let id = format!("default-{}", kind.name);
                let note = self.trouble(i);
                row(
                    &format!("{id}-r"),
                    tr_now!(kind.label),
                    note,
                    page,
                    |page| {
                        let options = apps
                            .iter()
                            .map(|(id, name)| format!("{id}={}", one_line(name)));
                        let options: Vec<_> = options.collect();
                        let icons: Vec<_> =
                            apps.iter().map(|(id, _)| app_icon(local(id))).collect();
                        let (options, icons) = (options.join("\n"), icons.join("\n"));
                        select_with_icons(&id, &options, &icons, first, page);
                    },
                );
            }
        });
    }
}

/// What an app is called among those of `byo-apps`
fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// Names come from files of others, and lines are between options.
fn one_line(name: &str) -> String {
    name.replace(char::is_control, " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_that_change() {
        let of = |name| KINDS.iter().find(|k| k.name == name).unwrap();
        let types = "image/png image/x-xcf application/pdf";
        assert_eq!(
            types_for(of("pictures"), types),
            ["image/png", "image/x-xcf"]
        );
        assert_eq!(types_for(of("documents"), types), ["application/pdf"]);
        let types = "text/html text/plain x-scheme-handler/http";
        assert_eq!(types_for(of("text"), types), ["text/plain"]);
        let web = [
            "x-scheme-handler/https",
            "text/html",
            "x-scheme-handler/http",
        ];
        assert_eq!(types_for(of("web"), types), web);
    }
}
