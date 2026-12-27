//! One picture on a phone: a finger pushes it to the side for the next one, or down to close it, and a tap hides the bar.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::{Page, Part};
use byo_kit::props::{get, number};

use crate::App;

/// From here on, it isn't a tap any more.
const CLEAR: f64 = 10.0;
/// How far down it has to go to be closed
const DOWN: f64 = 90.0;
/// Between two pictures
const GAP: f64 = 16.0;
/// How much at the bottom of a video is for its own controls, about
const CONTROLS: f64 = 180.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Side,
    Down,
}

pub struct Swipe {
    pointer: String,
    from: (f64, f64),
    at: (f64, f64),
    way: Option<Way>,
}

/// What it was in the end
#[derive(Debug, PartialEq)]
enum End {
    Tap,
    Next,
    Previous,
    Close,
    Nothing,
}

impl Swipe {
    /// Only the way that it began counts.
    fn moved(&self) -> (f64, f64) {
        let by = (self.at.0 - self.from.0, self.at.1 - self.from.1);
        match self.way {
            None => (0.0, 0.0),
            Some(Way::Side) => (by.0, 0.0),
            Some(Way::Down) => (0.0, by.1.max(0.0)),
        }
    }

    /// Returns whether it has just got clear what it is.
    fn go(&mut self, at: (f64, f64)) -> bool {
        self.at = at;
        let (x, y) = (at.0 - self.from.0, at.1 - self.from.1);
        if self.way.is_some() || x.abs().max(y.abs()) < CLEAR {
            return false;
        }
        self.way = Some(if x.abs() > y.abs() {
            Way::Side
        } else {
            Way::Down
        });
        true
    }

    fn end(&self, width: f64) -> End {
        let (x, y) = self.moved();
        let far = width / 5.0;
        match self.way {
            None => End::Tap,
            Some(Way::Side) if x < -far => End::Next,
            Some(Way::Side) if x > far => End::Previous,
            Some(Way::Down) if y > DOWN => End::Close,
            _ => End::Nothing,
        }
    }
}

impl App {
    /// A finger on the picture. Returns whether nobody else should get it.
    pub fn swipe_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (of("client-x"), of("client-y"));
        let pointer = get(props, "pointer-id").unwrap_or_default();
        let is_video = self.one_photo().is_some_and(|p| p.is_video);
        match kind {
            "pointerdown" => {
                // With a second finger, it is something else.
                let is_other = self.swipe.take().is_some();
                let is_for_controls = is_video && at.1 > self.height - CONTROLS;
                let is_first = get(props, "button").unwrap_or("0") == "0";
                if is_first && !is_other && !is_for_controls {
                    self.swipe = Some(Swipe {
                        pointer: pointer.to_owned(),
                        from: at,
                        at,
                        way: None,
                    });
                }
                self.draw();
                false
            }
            "pointermove" => {
                let Some(swipe) = self.swipe.as_mut().filter(|s| s.pointer == pointer) else {
                    return false;
                };
                if swipe.go(at) {
                    // What it has touched first, such as a video, doesn't get it any more.
                    let pointer = [val("pointer-id", pointer)];
                    self.page(|page| page.message("capture", "one-stage", &pointer));
                }
                let is_clear = self.swipe.as_ref().is_some_and(|s| s.way.is_some());
                if is_clear {
                    self.draw();
                }
                is_clear
            }
            "pointerup" => {
                let Some(swipe) = self.swipe.take_if(|s| s.pointer == pointer) else {
                    return false;
                };
                let end = swipe.end(self.width);
                match end {
                    // Videos show their controls with a tap.
                    End::Tap if is_video => return false,
                    End::Tap => self.is_bare = !self.is_bare,
                    End::Next if self.can("next") => return self.act("next", seat),
                    End::Previous if self.can("previous") => return self.act("previous", seat),
                    End::Close => return self.act("back", seat),
                    _ => {}
                }
                self.draw();
                true
            }
            "pointercancel" => {
                self.swipe = None;
                self.draw();
                false
            }
            _ => false,
        }
    }
}

/// The picture, and those next to it, which are there before they are needed
pub fn pictures(app: &App) -> Vec<Part> {
    let Some(one) = app.one.as_ref().filter(|_| app.is_phone) else {
        return Vec::new();
    };
    let (x, y) = app.swipe.as_ref().map_or((0.0, 0.0), Swipe::moved);
    let can_go = (x < 0.0 && app.can("next")) || (x > 0.0 && app.can("previous"));
    // There is nothing, so it only gives way.
    let x = if can_go { x } else { x / 4.0 };
    let motion = match app.swipe {
        Some(_) => "",
        None => "transition-transform duration-200 ease-out",
    };
    let all = one.at.saturating_sub(1)..=one.at + 1;
    let all = all.filter_map(|at| Some((at, app.photo_at(at)?)));
    let picture = |(at, photo): (usize, &crate::scan::Photo)| {
        let is_it = at == one.at;
        let place = (at as f64 - one.at as f64) * (app.width + GAP) + x;
        let (path, version) = app.library.shown(photo);
        let path = val("path", path.to_string_lossy());
        let mut props = vec![
            val(
                "class",
                format!("absolute left-0 top-0 w-full h-full {motion}"),
            ),
            val("translate-x", format!("{place:.0}")),
            val("translate-y", format!("{:.0}", if is_it { y } else { 0.0 })),
        ];
        let height = app.height.max(1.0);
        let scale = if is_it {
            1.0 - (y / height / 2.0).min(0.4)
        } else {
            1.0
        };
        props.push(val("scale", format!("{scale:.3}")));
        Part::new("view", format!("shot-{at}"), |id, page: &mut Page| {
            page.put_with("view", id, &props, |page| {
                if photo.is_video && !is_it {
                    // Only the one that is shown can play.
                    let class = "w-full h-full flex-row items-center justify-center";
                    page.view(&format!("{id}-still"), class, |page| {
                        let props = [path, val("size", "256")];
                        page.put("thumbnail", &format!("{id}-small"), &props);
                    });
                    return;
                }
                let props = [
                    path,
                    val("modified", version),
                    val("events", "load"),
                    val("class", "w-full h-full"),
                ];
                page.put("file-preview", &format!("{id}-picture"), &props);
            });
        })
    };
    all.map(picture).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_finger_wants() {
        let swipe = |x: f64, y: f64| {
            let mut swipe = Swipe {
                pointer: String::new(),
                from: (100.0, 100.0),
                at: (100.0, 100.0),
                way: None,
            };
            swipe.go((100.0 + x, 100.0 + y));
            swipe.end(390.0)
        };
        assert_eq!(swipe(3.0, -4.0), End::Tap);
        assert_eq!(swipe(-90.0, 30.0), End::Next);
        assert_eq!(swipe(90.0, 30.0), End::Previous);
        assert_eq!(swipe(40.0, 0.0), End::Nothing);
        assert_eq!(swipe(20.0, 120.0), End::Close);
        assert_eq!(swipe(0.0, -200.0), End::Nothing);
    }
}
