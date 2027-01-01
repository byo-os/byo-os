//! Changes how everything is drawn while it runs: with or without a GPU, and in which colors. See `SOFTWARE.md`.

use bevy::prelude::*;
use byo_raster::{Inks, Screen};

use super::painter::Painter;
use super::{Software, screen};
use crate::render::cover::Cover;
use crate::render::skip::NeedsFrame;
use crate::scale::DisplaySettingsProps;
use crate::screens::{Abilities, Screens, Source};
use crate::style::theme::Made;
use crate::wake::Waker;

/// What the compositor was started with
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Started {
    /// What the flags say, or nothing if a GPU draws, unless someone has chosen something else
    pub software: Option<Software>,
}

impl Started {
    /// A GPU can only draw if it was there from the beginning.
    pub fn has_gpu(&self) -> bool {
        self.software.is_none()
    }
}

/// The names of all ways to draw, as in the settings and for `screen` objects
const NAMES: [&str; 5] = ["gpu", "software", "plain", "direct", "simple"];

impl Software {
    /// There are only two colors.
    pub fn is_mono(&self) -> bool {
        match self.paper {
            Some(Screen::Mono) => true,
            Some(Screen::Inks(inks)) => inks.all().len() == 2,
            _ => false,
        }
    }

    /// There are so few colors that smooth edges would only be dots.
    pub fn is_rough(&self) -> bool {
        self.paper.is_some_and(|paper| !paper.is_smooth())
    }

    /// What is used if someone has chosen `renderer` and `colors`. A screen that only has `depth` bits for a pixel doesn't get
    /// more colors than that.
    pub fn chosen(
        started: &Started,
        renderer: Option<&str>,
        colors: Option<&str>,
        depth: Option<u32>,
    ) -> Option<Self> {
        let base = started.software.as_ref();
        let colors = colors.and_then(screen);
        let of_depth = match depth {
            Some(1) => Some(Screen::Mono),
            Some(4) => Some(Screen::Inks(Inks::vga())),
            Some(8) => Some(Screen::Indexed),
            Some(15) => Some(Screen::Bits(5, 5, 5)),
            Some(16) => Some(Screen::Bits(5, 6, 5)),
            _ => None,
        };
        let paper = match colors {
            Some(colors) => colors,
            None => base.and_then(|b| b.paper),
        };
        let paper = paper.or(of_depth);
        let mut new = base.cloned();
        let way = match renderer {
            Some("gpu") if started.has_gpu() => {
                new = None;
                None
            }
            Some("software") => Some((false, false, false)),
            Some("plain") => Some((false, true, false)),
            Some("direct") => Some((true, false, false)),
            Some("simple") => Some((true, false, true)),
            _ => None,
        };
        if let Some((is_direct, is_plain, is_simple)) = way {
            let new = new.get_or_insert_default();
            (new.is_direct, new.is_plain, new.is_simple) = (is_direct, is_plain, is_simple);
        }
        // A GPU can't draw with few colors.
        if paper.is_some() {
            new.get_or_insert_default();
        }
        if let Some(new) = &mut new {
            new.paper = paper;
            new.settle();
        }
        new
    }

    /// The name of how everything is drawn
    pub fn name(software: Option<&Self>) -> &'static str {
        match software {
            None => "gpu",
            Some(s) if s.is_simple => "simple",
            Some(s) if s.is_direct => "direct",
            Some(s) if s.is_plain => "plain",
            Some(_) => "software",
        }
    }

    /// Those that can be chosen without starting the compositor again
    pub fn names(started: &Started) -> &'static [&'static str] {
        &NAMES[usize::from(!started.has_gpu())..]
    }
}

/// The name of the colors of a screen, as in `--colors`
pub fn colors_name(colors: Option<Screen>) -> String {
    let inks = |inks: Inks| {
        let known = [
            ("16", Inks::vga()),
            ("cga", Inks::cga()),
            ("inks", Inks::six()),
        ];
        if let Some((name, _)) = known.iter().find(|(_, known)| *known == inks) {
            return (*name).to_owned();
        }
        let all = inks.all().iter();
        let all: Vec<String> = all
            .map(|ink| format!("#{:06x}", ink.color & 0xff_ffff))
            .collect();
        format!("inks:{}", all.join(","))
    };
    match colors {
        None => "all".into(),
        Some(Screen::Mono) => "mono".into(),
        Some(Screen::Gray(count)) => format!("gray{count}"),
        Some(Screen::Color(count)) => format!("color{count}"),
        Some(Screen::Bits(1, 1, 1)) => "8".into(),
        Some(Screen::Bits(2, 2, 2)) => "64".into(),
        Some(Screen::Bits(r, g, b)) => format!("{r}{g}{b}"),
        Some(Screen::Inks(list)) => inks(list),
        Some(Screen::Indexed) => "256".into(),
    }
}

/// PostUpdate system: draw in another way, if someone has chosen that or the screen has other colors. It has to come before
/// whatever depends on it.
pub fn choose(
    world: &mut World,
    settings: &mut QueryState<(&DisplaySettingsProps, &Made)>,
    abilities: &mut QueryState<&Abilities>,
) {
    let Some(started) = world.get_resource::<Started>() else {
        return;
    };
    let last = settings.iter(world).max_by_key(|(_, made)| made.0);
    let wish = |of: fn(&DisplaySettingsProps) -> &Option<String>| {
        last.and_then(|(props, _)| of(props).as_deref())
    };
    let main = world.get_resource::<Screens>().and_then(Screens::main);
    let window = main.and_then(|main| match main.source {
        Source::Window(window, _) => Some(window),
        Source::Virtual(_) => None,
    });
    let depth = window.and_then(|w| abilities.get(world, w).ok());
    let depth = depth.map(|a| a.depth);
    let new = Software::chosen(started, wish(|p| &p.renderer), wish(|p| &p.colors), depth);
    if new.as_ref() != world.get_resource::<Software>() {
        change(world, new);
    }
}

fn change(world: &mut World, new: Option<Software>) {
    let colors = colors_name(new.as_ref().and_then(|s| s.paper));
    info!(
        "drawn by {} now, colors: {colors}",
        Software::name(new.as_ref())
    );
    let old = world.remove_non_send::<Painter>();
    // Nobody else would draw the picture that hides a change of the theme.
    world.get_resource_or_init::<Cover>().is_off = new.is_some();
    match new {
        Some(new) => {
            let painter = match old {
                Some(old) => old.changed(&new),
                None => Painter::new(&new),
            };
            world.insert_non_send(painter);
            world.insert_resource(new);
        }
        None => {
            world.remove_resource::<Software>();
            #[cfg(feature = "gpu")]
            if let Some(pages) = world.get_resource::<super::gpu::Pages>() {
                pages.clear();
            }
        }
    }
    if let Some(needs_frame) = world.get_resource::<NeedsFrame>() {
        needs_frame.set();
    }
    if let Some(waker) = world.get_resource::<Waker>() {
        waker.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(started: Option<Software>, renderer: &str, colors: &str, depth: u32) -> String {
        let started = Started { software: started };
        let some = |text: &'static str| Some(text).filter(|t| !t.is_empty());
        let [renderer, colors] =
            [renderer, colors].map(|t| some(Box::leak(t.to_owned().into_boxed_str())));
        let new = Software::chosen(&started, renderer, colors, Some(depth));
        let colors = colors_name(new.as_ref().and_then(|s| s.paper));
        format!("{} {colors}", Software::name(new.as_ref()))
    }

    #[test]
    fn what_is_chosen() {
        for (renderer, colors, depth, wanted) in [
            ("", "", 32, "gpu all"),
            ("auto", "auto", 32, "gpu all"),
            ("software", "", 32, "software all"),
            ("simple", "565", 32, "simple 565"),
            // A GPU always has all colors.
            ("gpu", "256", 32, "software 256"),
            ("", "mono", 32, "plain mono"),
            ("", "nonsense", 32, "gpu all"),
        ] {
            let is = chosen(None, renderer, colors, depth);
            assert_eq!(is, wanted, "{renderer} {colors}");
        }
        for (renderer, colors, depth, wanted) in [
            ("", "", 32, "software all"),
            ("gpu", "", 32, "software all"),
            ("", "", 16, "software 565"),
            ("", "all", 8, "software 256"),
            ("direct", "", 4, "direct 16"),
            ("", "gray4", 16, "plain gray4"),
        ] {
            let is = chosen(Some(Software::default()), renderer, colors, depth);
            assert_eq!(is, wanted, "{renderer} {colors}");
        }
        let paper = Software {
            is_eink: true,
            is_simple: true,
            is_direct: true,
            paper: Some(Screen::Gray(16)),
            ..default()
        };
        assert_eq!(chosen(Some(paper), "", "", 32), "simple gray16");
    }

    #[test]
    fn names_are_those_that_are_read() {
        for name in [
            "all",
            "mono",
            "gray4",
            "gray16",
            "cga",
            "8",
            "16",
            "64",
            "256",
            "332",
            "444",
            "555",
            "565",
            "inks",
            "inks:#000000,#ffffff,#ff8000",
        ] {
            let colors = screen(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(colors_name(colors), name);
        }
    }
}
