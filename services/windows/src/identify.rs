//! Which screen is which: for a few seconds, each one shows its number and name in the middle of it. The numbers are the
//! same as in Settings > Display, which asks for that with `.identify`.

use byo_kit::out::val;
use byo_kit::tr;

use super::*;

const TAKES: Duration = Duration::from_secs(3);
/// In front of all windows
const IN_FRONT: &str = "695000";
/// How large a card is, if the screen isn't very small
const CARD: Size = Size { w: 280.0, h: 220.0 };

impl Daemon {
    /// The names of all screens that someone at this computer sees, and where they are, in the order of their numbers:
    /// the main one is the first, and the others are ordered by their plugs.
    fn numbered_screens(&self) -> Vec<(String, Area)> {
        let main = self.known.main().map(|s| s.id.as_str());
        let mut all: Vec<_> = self.known.iter().filter(|s| s.of.is_none()).collect();
        all.sort_by_key(|&s| (Some(s.id.as_str()) != main, s.key()));
        let of = |s: &byo::screens::Screen| {
            let display = self.displays.iter().find(|d| d.id == s.id)?;
            let name = match s.name.is_empty() {
                true => tr!("Display"),
                false => s.name.as_str(),
            };
            Some((name.to_owned(), display.area))
        };
        all.into_iter().filter_map(of).collect()
    }

    /// Show the numbers for a while, or for longer if they are there already.
    pub fn identify(&mut self) -> io::Result<()> {
        self.stop_identifying()?;
        let screens = self.numbered_screens();
        Emitter::new(&mut self.out).frame(|em| {
            for (i, (name, area)) in screens.iter().enumerate() {
                let size = Size {
                    w: CARD.w.min(area.size.w),
                    h: CARD.h.min(area.size.h),
                };
                let center = area.center();
                let place = Area {
                    at: Point {
                        x: (center.x - size.w / 2.0).round(),
                        y: (center.y - size.h / 2.0).round(),
                    },
                    size,
                };
                let class = "absolute flex-col items-center justify-center gap-1 px-4 rounded-2xl overflow-clip \
                             bg-surface border border-line pointer-events-none";
                let mut card = vec![
                    val("class", class),
                    val("order", IN_FRONT),
                    val("transition", "opacity 200ms ease-out"),
                    val("enter", "opacity-0"),
                    val("exit", "opacity-0"),
                ];
                card.extend(place.props());
                let id = format!("identify{i}");
                em.upsert_with("view", &id, &card, |em| {
                    let number = [
                        val("content", (i + 1).to_string()),
                        val("class", "text-[112px] font-semibold text-fg"),
                    ];
                    em.upsert("text", &format!("{id}-number"), &number)?;
                    let name = [
                        val("content", name.as_str()),
                        val("class", "max-w-full truncate text-lg text-fg-muted"),
                    ];
                    em.upsert("text", &format!("{id}-name"), &name)
                })?;
            }
            Ok(())
        })?;
        self.identified = Some((screens.len(), Instant::now() + TAKES));
        Ok(())
    }

    pub fn stop_identifying(&mut self) -> io::Result<()> {
        let Some((count, _)) = self.identified.take() else {
            return Ok(());
        };
        Emitter::new(&mut self.out)
            .frame(|em| (0..count).try_for_each(|i| em.destroy("view", &format!("identify{i}"))))
    }

    pub fn wake_identified(&mut self, now: Instant) -> io::Result<()> {
        match self.identified {
            Some((_, until)) if until <= now => self.stop_identifying(),
            _ => Ok(()),
        }
    }
}
