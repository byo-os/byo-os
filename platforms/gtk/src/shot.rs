//! `BYO_HOST_SHOT`: a picture of the first window, for tests and for comparing hosts with each other

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::content::Content;

/// So long, nothing must have changed.
const QUIET: Duration = Duration::from_millis(700);
/// Something always moves, such as a caret. Then it is taken anyway.
const PATIENCE: Duration = Duration::from_secs(10);

pub struct Shot {
    path: PathBuf,
    ends: bool,
    /// When there was something to see for the first time
    first: Option<Instant>,
    /// When something has changed last
    last: Instant,
    is_waiting: bool,
}

impl Shot {
    pub fn wanted() -> Option<Self> {
        let path = std::env::var_os("BYO_HOST_SHOT").filter(|p| !p.is_empty())?;
        Some(Self {
            path: path.into(),
            ends: std::env::var("BYO_HOST_SHOT_EXIT").is_ok_and(|v| v == "1"),
            first: None,
            last: Instant::now(),
            is_waiting: false,
        })
    }

    /// Something else is in the window now.
    pub fn changed(&mut self) {
        self.last = Instant::now();
        self.first.get_or_insert(self.last);
        if !self.is_waiting {
            self.is_waiting = true;
            wait(QUIET);
        }
    }

    /// How long it still has to be quiet, or nothing if it is time
    fn left(&self) -> Option<Duration> {
        let quiet = QUIET.checked_sub(self.last.elapsed())?;
        let patience = PATIENCE.checked_sub(self.first?.elapsed())?;
        Some(quiet.min(patience)).filter(|l| !l.is_zero())
    }

    /// Whether that is all
    pub fn take(&self, content: &Content) -> bool {
        match save(content, &self.path) {
            Ok(()) => eprintln!(
                "byo-host-gtk: a picture of the window is in {}",
                self.path.display()
            ),
            Err(e) => eprintln!("byo-host-gtk: can't make a picture of the window: {e}"),
        }
        self.ends
    }
}

fn wait(time: Duration) {
    glib::timeout_add_local_once(time, || {
        crate::host::with(|host| {
            let Some(shot) = &host.shot else {
                return;
            };
            match shot.left() {
                Some(left) => wait(left),
                None => host.take_shot(),
            }
        });
    });
}

fn save(content: &Content, path: &Path) -> Result<(), String> {
    let (width, height) = (f64::from(content.width()), f64::from(content.height()));
    let native = content.native().ok_or("it isn't in a window")?;
    let renderer = native.renderer().ok_or("the window has no renderer")?;
    let scale = native.surface().map_or(1.0, |s| s.scale());
    let snapshot = gtk::Snapshot::new();
    snapshot.scale(scale as f32, scale as f32);
    gtk::WidgetPaintable::new(Some(content)).snapshot(&snapshot, width, height);
    let node = snapshot.to_node().ok_or("nothing is in it")?;
    let size = |length: f64| (length * scale).round() as f32;
    let area = gtk::graphene::Rect::new(0.0, 0.0, size(width), size(height));
    let texture: gdk::Texture = renderer.render_texture(&node, Some(&area));
    texture.save_to_png(path).map_err(|e| e.to_string())
}
