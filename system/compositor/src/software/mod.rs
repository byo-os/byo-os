//! Draws everything without a GPU, with the crate `byo-raster`. See `SOFTWARE.md`.
//!
//! Everything else stays as it is: layout, groups and glass are arranged as for the GPU. [`collect`] finds out what each
//! camera would draw, [`painter`] draws what of that has changed, and [`present`] puts it into the windows.

mod areas;
#[cfg(not(feature = "gpu"))]
mod cameras;
pub mod collect;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod live;
pub mod output;
pub mod painter;
pub mod pictures;
mod present;
mod store;
mod surface;
#[cfg(test)]
mod tests;

use bevy::prelude::*;
#[cfg(feature = "gpu")]
use bevy::render::{
    RenderPlugin,
    settings::{RenderCreation, WgpuSettings},
};
use byo_raster::{Inks, Screen};

use crate::render::cover::Cover;

/// There is no GPU, or it isn't used. See `SOFTWARE.md` for the flags.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Software {
    /// All is drawn right into the picture of the screen, without pictures for groups, layers and glass
    pub is_direct: bool,
    /// Nothing is blurred, bent or mirrored behind glass and bubbles, which have a color of their own instead. This is always
    /// so if all is drawn directly.
    pub is_plain: bool,
    /// Nothing moves or fades, and there are no soft shadows and no relief
    pub is_simple: bool,
    /// The colors that there are, if these are only a few
    pub paper: Option<Screen>,
    /// It takes a while to show something, and each time leaves traces.
    pub is_eink: bool,
}

/// What someone has started the compositor with is wrong.
#[derive(Debug, PartialEq)]
pub struct WrongFlag(pub String);

impl Software {
    /// What the flags say. Without any, it is used if there is no GPU.
    pub fn from_args(
        args: &[String],
        has_gpu: impl FnOnce() -> bool,
    ) -> Result<Option<Self>, WrongFlag> {
        let mut found: Option<Self> = None;
        let mut wants_gpu = false;
        for arg in args {
            let (name, value) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (arg.as_str(), None),
            };
            let wrong = || WrongFlag(arg.clone());
            match (name, value) {
                // Without the feature, there is nothing that could use it.
                ("--gpu", None) if cfg!(feature = "gpu") => wants_gpu = true,
                ("--gpu", None) => return Err(wrong()),
                ("--software", value) => {
                    let new = found.get_or_insert_default();
                    match value {
                        None | Some("composited") => {}
                        Some("plain") => new.is_plain = true,
                        Some("direct") => new.is_direct = true,
                        Some("simple") => (new.is_direct, new.is_simple) = (true, true),
                        _ => return Err(wrong()),
                    }
                }
                ("--eink", value) => {
                    let new = found.get_or_insert_default();
                    (new.is_direct, new.is_simple) = (true, true);
                    new.is_eink = true;
                    new.paper = Some(match value {
                        Some("mono") => Screen::Mono,
                        Some("gray4") => Screen::Gray(4),
                        None | Some("gray16") => Screen::Gray(16),
                        Some("color") => Screen::Color(16),
                        Some("color6") => Screen::Inks(Inks::six()),
                        Some(list) => {
                            let inks = list.strip_prefix("inks:").and_then(Inks::parse);
                            Screen::Inks(inks.ok_or_else(wrong)?)
                        }
                    });
                }
                ("--colors", value) => {
                    let colors = value.and_then(screen).ok_or_else(wrong)?;
                    found.get_or_insert_default().paper = colors;
                }
                _ => {}
            }
        }
        if found.is_none() && !wants_gpu && (cfg!(not(feature = "gpu")) || !has_gpu()) {
            found = Some(Self::default());
        }
        if let Some(found) = &mut found {
            found.settle();
        }
        Ok(found)
    }

    /// With few colors, what is seen through glass would only be dirt, and nobody could say what letters on it look good in.
    fn settle(&mut self) {
        self.is_plain |= self.paper.is_some_and(|p| !p.is_smooth());
    }

    /// The renderer of Bevy, which doesn't look for a GPU then
    #[cfg(feature = "gpu")]
    pub fn no_gpu() -> RenderPlugin {
        RenderPlugin {
            render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                backends: None,
                ..default()
            })),
            ..default()
        }
    }

    /// Have the app draw this way.
    pub fn build(self, app: &mut App) {
        #[cfg(not(feature = "gpu"))]
        cameras::build(app);
        let painter = painter::Painter::new(&self);
        // Nobody would draw the picture that hides a change of the theme.
        app.world_mut().get_resource_or_init::<Cover>().is_off = true;
        crate::font::use_tuned(app.world_mut());
        app.insert_resource(live::Started {
            software: Some(self.clone()),
        });
        app.insert_resource(self)
            .insert_non_send(painter)
            .add_systems(Last, painter::draw);
    }

    /// Have a GPU draw, from which all can be changed to this while it runs.
    #[cfg(feature = "gpu")]
    pub fn build_later(app: &mut App) {
        app.init_resource::<live::Started>()
            .add_systems(Last, painter::draw);
        gpu::build(app);
    }
}

/// Have the allocator give memory back to the system. Otherwise, glibc has up to eight heaps for each core, and keeps what is
/// free in each of them, which is a lot after some pictures have come and gone. Only few threads need any memory here.
///
/// Call this before there are other threads.
pub fn keep_little_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: These only change numbers in the allocator.
    unsafe {
        /// Larger ones are apart, and are gone as soon as they are free.
        const LARGE: libc::c_int = 128 * 1024;
        libc::mallopt(libc::M_ARENA_MAX, 1);
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE);
        libc::mallopt(libc::M_TRIM_THRESHOLD, LARGE);
    }
}

/// The colors that a screen has, by how many there are or by how many bits each of red, green and blue has. `Some(None)` is
/// all of them.
pub fn screen(name: &str) -> Option<Option<Screen>> {
    Some(Some(match name {
        "all" | "24" | "32" => return Some(None),
        "2" | "mono" => Screen::Mono,
        "gray4" => Screen::Gray(4),
        "gray16" => Screen::Gray(16),
        "gray64" => Screen::Gray(64),
        "cga" => Screen::Inks(Inks::cga()),
        "8" => Screen::Bits(1, 1, 1),
        "16" | "vga" => Screen::Inks(Inks::vga()),
        "64" => Screen::Bits(2, 2, 2),
        "256" => Screen::Indexed,
        "332" => Screen::Bits(3, 3, 2),
        "444" => Screen::Bits(4, 4, 4),
        "555" => Screen::Bits(5, 5, 5),
        "565" => Screen::Bits(5, 6, 5),
        "color16" => Screen::Color(16),
        "inks" => Screen::Inks(Inks::six()),
        _ => Screen::Inks(name.strip_prefix("inks:").and_then(Inks::parse)?),
    }))
}

/// Whether the system knows of a GPU. Drivers that only pretend to be one are slower than what is here.
pub fn has_gpu() -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    let is_there = |path: &str| std::path::Path::new(path).exists();
    let nodes = std::fs::read_dir("/dev/dri").into_iter().flatten();
    let mut nodes = nodes.flatten();
    nodes.any(|n| n.file_name().to_string_lossy().starts_with("renderD"))
        // NVIDIA's own driver, and that of Windows for Linux in it
        || is_there("/dev/nvidia0")
        || is_there("/dev/dxg")
}
