//! What makes the installer look like ours: the steps at the side, and what it tells about the system while it copies.

use std::time::{Duration, Instant};

use byo_kit::out::{Image, Out, SharedOut, val};
use byo_kit::page::{Page, Part, Parts, Sent};
use byo_kit::{icons, live, tr, tr_later, tr_now, wallpaper};

/// How wide the side is, and how high at least, which depends on the window
const SIDE: (u32, u32) = (224, 620);
/// How much space there is for a picture above a text
const STAGE: (u32, u32) = (600, 200);
/// For screens with a scale
const DENSITY: u32 = 2;
/// For a system without a logo of its own
const LOGO: &[u8] = include_bytes!("../../../../assets/byo-logo.png");
const LOGO_WIDTH: u32 = 112;
/// How long one of the pages about the system is shown
const TURN: Duration = Duration::from_secs(12);

/// Something that people can look forward to
struct Feature {
    title: &'static str,
    text: &'static str,
    icons: [&'static str; 4],
}

/// Only what is there after the installation, without setting up anything else
const FEATURES: [Feature; 7] = [
    Feature {
        title: tr_later!("Make It Yours"),
        text: tr_later!(
            "Choose a theme, colors, icons, and a wallpaper in Settings. Windows can go to a dock or to a taskbar."
        ),
        icons: [
            "app:byo-preferences",
            "app:byo-font-book",
            "app:byo-icon-browser",
            "app:byo-paint",
        ],
    },
    Feature {
        title: tr_later!("Apps for Every Day"),
        text: tr_later!(
            "Mail, calendars, photos, maps, notes, and many more are already installed."
        ),
        icons: [
            "app:byo-mailbox",
            "app:byo-agenda",
            "app:byo-photos",
            "app:byo-maps",
        ],
    },
    Feature {
        title: tr_later!("Your Devices Work Together"),
        text: tr_later!(
            "Copy on one device and paste on another, send files, and share folders with family and friends."
        ),
        icons: [
            "app:byo-remote-desktop",
            "app:byo-clipboard-history",
            "app:byo-remote-apps",
            "app:byo-explorer",
        ],
    },
    Feature {
        title: tr_later!("Private From the Start"),
        text: tr_later!(
            "Nothing is sent to an online service before you agree. Other apps ask before they use your calendars, contacts, or screen."
        ),
        icons: [
            "app:byo-keyring",
            "app:byo-rules",
            "app:byo-address-book",
            "app:byo-camera",
        ],
    },
    Feature {
        title: tr_later!("Keep Your Files Safe"),
        text: tr_later!(
            "Backups copies your files to a disk, a folder, or another device, and shows them as they were before."
        ),
        icons: [
            "app:byo-backup-browser",
            "app:byo-explorer",
            "app:byo-disk-utility",
            "app:byo-disk-usage",
        ],
    },
    Feature {
        title: tr_later!("Other Apps Fit In"),
        text: tr_later!(
            "Apps made for GNOME and KDE get the same colors and controls as the rest of the desktop."
        ),
        icons: [
            "app:byo-preferences",
            "app:byo-terminal",
            "app:byo-machines",
            "app:byo-containers",
        ],
    },
    Feature {
        title: tr_later!("Find Out More"),
        text: tr_later!(
            "The Help menu of each app explains what it can do. Help also has the manual pages of all commands."
        ),
        icons: [
            "app:byo-help",
            "app:byo-lexicon",
            "app:byo-reader",
            "app:byo-character-map",
        ],
    },
];

/// A picture for bright windows, and one for dark ones
struct Backdrop {
    images: [Image; 2],
    size: (u32, u32),
}

impl Backdrop {
    fn new(size: (u32, u32), out: &mut Out) -> Self {
        let large = (size.0 * DENSITY, size.1 * DENSITY);
        let images = [true, false].map(|is_light| out.upload(&wallpaper::own(large, is_light)));
        Self { images, size }
    }

    /// Behind all else in a view that is `relative`. It keeps its shape where there is less space.
    fn show(&self, id: &str, place: &str, page: &mut Page) {
        let (width, height) = self.size;
        for (image, scheme) in self.images.iter().zip(["light", "dark"]) {
            let other = if scheme == "light" { "dark" } else { "light" };
            let class =
                format!("absolute left-0 {place} w-[{width}px] h-[{height}px] {other}:hidden");
            let props = [val("class", class), image.prop("background-image")];
            page.put("view", &format!("{id}-{scheme}"), &props);
        }
    }
}

/// The pictures, and what of this is shown
pub struct Look {
    side: Backdrop,
    stage: Backdrop,
    logo: Option<(Image, u32)>,
    steps: Parts,
    words: Sent,
    slide: Parts,
    at: usize,
    /// When the next page comes, unless someone turns them by themselves
    next: Option<Instant>,
}

impl Look {
    pub fn new(out: &SharedOut) -> Self {
        let file = live::system_logo().and_then(|path| std::fs::read(path).ok());
        let size = LOGO_WIDTH * DENSITY;
        let logo = file.and_then(|data| icons::decode(&data, size));
        let logo = logo.or_else(|| icons::decode(LOGO, size));
        let mut out = out.lock();
        Self {
            side: Backdrop::new(SIDE, &mut out),
            stage: Backdrop::new(STAGE, &mut out),
            logo: logo.map(|p| (out.upload(&p), p.height * LOGO_WIDTH / p.width.max(1))),
            steps: Parts::default(),
            words: Sent::default(),
            slide: Parts::default(),
            at: 0,
            next: None,
        }
    }

    /// The side, which isn't there if the window is narrow
    pub fn side(&self, page: &mut Page) {
        let class = format!(
            "relative hidden @2xl:flex w-[{}px] h-full flex-none flex-col gap-8 px-5 pt-7 pb-6 bg-surface overflow-clip rounded-bl-concentric",
            SIDE.0
        );
        page.view("side", &class, |page| {
            self.side
                .show("side-back", "bottom-0 rounded-bl-concentric", page);
            if let Some((logo, height)) = &self.logo {
                let class = format!("flex-none w-[{LOGO_WIDTH}px] h-[{height}px] rounded-md");
                let props = [
                    val("class", class),
                    val("aria-label", live::system_name()),
                    logo.prop("background-image"),
                ];
                page.put("view", "logo", &props);
            }
            page.view("steps", "w-full flex-col gap-1", |_| ());
        });
    }

    /// All texts are in another language now.
    pub fn draw_again(&mut self) {
        (self.steps, self.slide) = (Parts::default(), Parts::default());
        self.words = Sent::default();
    }

    /// Show which steps are done. `at` is the one that someone is at, if it is one of them.
    pub fn show_steps(&mut self, names: &[&'static str], at: Option<usize>, page: &mut Page) {
        let parts = names.iter().enumerate().map(|(i, name)| {
            let name = *name;
            let (is_done, is_now) = (at.is_some_and(|at| i < at), at == Some(i));
            Part::new("view", format!("step-{i}"), move |id, page| {
                let class = "w-full flex-row items-center gap-3 py-1.5";
                page.view(id, class, |page| {
                    let class = match (is_done, is_now) {
                        (true, _) => "bg-fg/25",
                        (_, true) => "bg-fg",
                        _ => "border border-fg/50",
                    };
                    let round = "w-6 h-6 flex-none rounded-full flex items-center justify-center";
                    page.view(
                        &format!("{id}-round"),
                        &format!("{round} {class}"),
                        |page| {
                            if is_done {
                                // Symbols of some themes have colors, which are hard to see on this.
                                let class = "text-sm font-bold text-fg";
                                page.text(&format!("{id}-done"), "✓", class);
                                return;
                            }
                            let color = if is_now { "text-surface" } else { "text-fg" };
                            let class = format!("text-xs font-semibold tabular-nums {color}");
                            page.text(&format!("{id}-number"), &(i + 1).to_string(), &class);
                        },
                    );
                    let class = match is_now {
                        true => "text-sm font-semibold text-fg",
                        false => "text-sm text-fg",
                    };
                    page.text(&format!("{id}-name"), name, &format!("{class} truncate"));
                });
            })
        });
        self.steps.update("steps", parts.collect(), page);
    }

    /// Where the pages about the system are
    pub fn stage(&mut self, page: &mut Page) {
        self.words = Sent::default();
        self.slide = Parts::default();
        let class = "w-full flex-1 min-h-0 flex-col items-center justify-center gap-5";
        page.view("about-system", class, |page| {
            let (width, height) = STAGE;
            let class = format!(
                "relative w-full max-w-[{width}px] h-[{height}px] shrink min-h-[104px] flex-row items-center justify-center bg-surface \
                 rounded-xl overflow-clip"
            );
            let props = [val("class", class), val("clip-corners", "true")];
            page.put_with("layer", "stage", &props, |page| {
                self.stage.show("stage-back", "top-0", page);
                page.view("stage-icons", "relative flex-row", |_| ());
            });
            page.view("words", "w-full flex-col items-center gap-2 min-h-[84px]", |page| {
                page.text("words-title", "", "text-xl font-semibold text-fg text-center");
                let class = "text-sm text-fg-muted text-center w-full max-w-md";
                page.text("words-text", "", class);
            });
            let class = "flex-row items-center gap-2";
            page.view("turn", class, |page| {
                let turn = |id: &str, label: &str, icon: &str, page: &mut Page| {
                    let props = [
                        val("icon", icon),
                        val("aria-label", label),
                        val("variant", "ghost"),
                        val("size", "sm"),
                    ];
                    page.put("button", id, &props);
                };
                turn("earlier", tr!("Previous"), "sf:chevron.left fd:go-previous", page);
                page.view("dots", "flex-row items-center gap-1.5", |page| {
                    for i in 0..FEATURES.len() {
                        page.view(&format!("dot-{i}"), "", |_| ());
                    }
                });
                turn("later", tr!("Next"), "sf:chevron.right fd:go-next", page);
            });
        });
    }

    /// The page about the system that it is at
    pub fn show_feature(&mut self, page: &mut Page) {
        let Some(feature) = FEATURES.get(self.at) else {
            return;
        };
        let words = &mut self.words;
        words.patch(
            "text",
            "words-title",
            &[val("content", tr_now!(feature.title))],
            page,
        );
        words.patch(
            "text",
            "words-text",
            &[val("content", tr_now!(feature.text))],
            page,
        );
        for i in 0..FEATURES.len() {
            let color = if i == self.at { "bg-fg" } else { "bg-fg/25" };
            let class = format!("w-1.5 h-1.5 rounded-full {color}");
            words.patch("view", &format!("dot-{i}"), &[val("class", class)], page);
        }
        let at = self.at;
        let icons = Part::new("view", format!("icons-{at}"), move |id, page| {
            page.view(id, "flex-row items-center gap-6", |page| {
                for (i, name) in feature.icons.iter().enumerate() {
                    // The first one is what it is about.
                    let size = if i == 0 { 88.0 } else { 56.0 };
                    page.any_icon(&format!("{id}-{i}"), name, size, "flex-none");
                }
            });
        });
        self.slide.update("stage-icons", vec![icons], page);
    }

    /// Begin with the first page about the system.
    pub fn begin(&mut self) {
        self.at = 0;
        self.next = Some(Instant::now() + TURN);
    }

    /// Someone wants another one, and it stays at that.
    pub fn turn(&mut self, is_later: bool) {
        let count = FEATURES.len();
        self.at = (self.at + if is_later { 1 } else { count - 1 }) % count;
        self.next = None;
    }

    /// Returns whether it is time for another one.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        if self.next.is_none_or(|next| next > now) {
            return false;
        }
        self.turn(true);
        self.next = Some(now + TURN);
        true
    }

    /// How long this one stays
    pub fn wait(&self) -> Option<Duration> {
        let next = self.next?;
        Some(next.saturating_duration_since(Instant::now()))
    }
}

/// What to know before one begins, with an icon for each
pub fn hints(page: &mut Page) {
    let system = live::system_name();
    let hints = [
        (
            "sf:play.circle fd:media-playback-start",
            tr!("Try it first").to_owned(),
            tr!(
                "Everything works from the disc or USB drive. Changes that you make are lost when you restart."
            ),
        ),
        (
            "sf:internaldrive fd:drive-harddisk",
            tr!("Install {system} on a disk", system),
            tr!(
                "Use all of a disk, or only its free space next to another system. Nothing is changed before you agree at the end."
            ),
        ),
        (
            "sf:clock fd:preferences-system-time",
            tr!("Keep working meanwhile").to_owned(),
            tr!("A few questions, and then the system is copied while you use other apps."),
        ),
    ];
    page.view("hints", "w-full flex-col gap-6 pt-4 pb-6", |page| {
        for (i, (icon, title, text)) in hints.iter().enumerate() {
            let id = format!("hint-{i}");
            page.view(&id, "w-full flex-row items-start gap-4", |page| {
                page.any_icon(&format!("{id}-icon"), icon, 26.0, "flex-none text-accent");
                page.view(
                    &format!("{id}-texts"),
                    "flex-1 min-w-0 flex-col gap-0.5",
                    |page| {
                        let class = "w-full text-sm font-semibold text-fg";
                        page.text(&format!("{id}-title"), title, class);
                        page.text(&format!("{id}-text"), text, "w-full text-sm text-fg-muted");
                    },
                );
            });
        }
    });
}

/// What is big in the middle at the end
pub fn mark(icon: &str, color: &str, page: &mut Page) {
    page.view("mark", "w-full flex-row justify-center pt-6 pb-2", |page| {
        let props = [val("name", icon), val("size", "72"), val("class", color)];
        page.put("icon", "mark-icon", &props);
    });
}

/// Something that only says how far one is, for narrow windows
pub fn place(names: &[&'static str], at: Option<usize>, page: &mut Page) {
    let Some(at) = at else { return };
    let text = tr!(
        "Step {step, number} of {count, number}",
        step = at + 1,
        count = names.len()
    );
    page.text(
        "place",
        &text,
        "@2xl:hidden text-xs text-fg-muted w-full shrink-0",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_are_of_our_apps() {
        let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let all: String = std::fs::read_dir(apps)
            .unwrap()
            .filter_map(|app| std::fs::read_to_string(app.ok()?.path().join("app.toml")).ok())
            .collect();
        for icon in FEATURES.iter().flat_map(|f| f.icons) {
            let program = icon.strip_prefix("app:").unwrap();
            assert!(all.contains(&format!("program = \"{program}\"")), "{icon}");
        }
    }
}
