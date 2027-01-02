//! What one chooses a color with: gradients, a wheel, a spectrum, crayons and swatches. Each can be a view of its own in
//! an app, and all of them together are the [`Chooser`](crate::chooser::Chooser).

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Part;
use byo_kit::props::{get, has, number};

use crate::color::{Color, Hsb};
use crate::crayons;
use crate::cx::{Answer, Cx, Pictures, Told};
use crate::saved::Saved;
use crate::tone::{Channel, Tone};

/// The props of a view, and what is in it
pub type Drawn = (Vec<Prop>, Vec<Part>);

pub fn part(id: String, (props, parts): Drawn) -> Part {
    Part::new("view", id, |id, page| {
        page.put_with("view", id, &props, |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
    })
}

/// What a view is like, besides its color
pub struct Look<'a> {
    /// The parts that are in it are called that, and more.
    pub id: String,
    pub label: &'a str,
    pub class: &'a str,
    pub is_disabled: bool,
}

const DRAGGED: &str = "pointerdown,pointermove,pointerup,keydown";

/// How far the middle of the knob is from the end of a slider, with the line around that
const END: f64 = 9.0;

/// How large the wheel is without any other size
pub const WHEEL: f64 = 180.0;

pub fn px(length: f64) -> String {
    format!("{length:.1}")
}

fn percent(part: f64) -> String {
    format!("{:.2}%", part * 100.0)
}

/// Whatever is behind a color that one can see through
fn checker(x: usize, y: usize) -> Color {
    match (x / 4 + y / 4) % 2 {
        0 => Color::WHITE,
        _ => Color::new(0.8, 0.8, 0.8),
    }
}

fn picture(width: usize, height: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Picture {
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    Picture {
        width: width as u32,
        height: height as u32,
        rgba: pixels.flat_map(|(x, y)| f(x, y)).collect(),
    }
}

/// Hue around the center, and saturation from there to the edge
fn wheel_at(x: f64, y: f64) -> (f64, f64) {
    (y.atan2(x).to_degrees().rem_euclid(360.0), x.hypot(y))
}

fn wheel_picture(size: usize) -> Picture {
    let radius = size as f64 / 2.0;
    picture(size, size, |x, y| {
        let (dx, dy) = (x as f64 + 0.5 - radius, y as f64 + 0.5 - radius);
        let (h, away) = wheel_at(dx, dy);
        let color = Hsb {
            h,
            s: (away / radius).min(1.0),
            b: 1.0,
        };
        let edge = (radius - away).clamp(0.0, 1.0);
        color.color().with_alpha(edge).bytes()
    })
}

/// How much of the hues is on the spectrum. 360 would be red again.
const HUES: f64 = 359.9;

/// All hues next to each other, from white over the color itself to black
fn spectrum_at(x: f64, y: f64) -> Hsb {
    let y = y.clamp(0.0, 1.0) * 2.0;
    Hsb {
        h: x.clamp(0.0, 1.0) * HUES,
        s: y.min(1.0),
        b: (2.0 - y).min(1.0),
    }
}

/// Where a color is on the spectrum, or the next one to it, and whether it is really there
fn on_spectrum(hsb: Hsb) -> (f64, f64, bool) {
    let y = f64::midpoint(hsb.s, 1.0 - hsb.b);
    let is_there = hsb.s > 0.99 || hsb.b > 0.99;
    ((hsb.h / HUES).min(1.0), y, is_there)
}

// -- Something that one drags on ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    Slider { channel: Channel, is_vertical: bool },
    Wheel,
    Spectrum,
}

impl Surface {
    /// What there is below the pointer
    fn at(self, tone: &Tone, props: &[Prop]) -> Tone {
        let of = |name| number(props, name).unwrap_or(0.0);
        let along = |at: f64, all: f64| (at - END) / (all - 2.0 * END).max(1.0);
        let (x, y) = (of("x"), of("y"));
        let (width, height) = (of("width").max(1.0), of("height").max(1.0));
        match self {
            Self::Slider {
                channel,
                is_vertical,
            } => {
                let to = match is_vertical {
                    true => 1.0 - along(y, height),
                    false => along(x, width),
                };
                tone.moved(channel, to)
            }
            Self::Wheel => on_wheel(tone, 2.0 * x / width - 1.0, 2.0 * y / height - 1.0),
            Self::Spectrum => tone.with_hsb(spectrum_at(x / width, y / height)),
        }
    }

    /// Where an arrow key goes from here
    fn key(self, tone: &Tone, props: &[Prop]) -> Option<Tone> {
        if has_modifier(props) {
            return None;
        }
        let (across, down) = match get(props, "key")? {
            "ArrowLeft" => (-1.0, 0.0),
            "ArrowRight" => (1.0, 0.0),
            "ArrowUp" => (0.0, -1.0),
            "ArrowDown" => (0.0, 1.0),
            _ => return None,
        };
        let step = if has(props, "mod-shift") { 0.1 } else { 0.01 };
        let (across, down) = (across * step, down * step);
        Some(match self {
            Self::Slider { channel, .. } => {
                tone.moved(channel, tone.value(channel) + across - down)
            }
            Self::Wheel => {
                let (sin, cos) = tone.hsb.h.to_radians().sin_cos();
                on_wheel(tone, cos * tone.hsb.s + across, sin * tone.hsb.s + down)
            }
            Self::Spectrum => {
                let (x, y, _) = on_spectrum(tone.hsb);
                tone.with_hsb(spectrum_at(x + across, y + down))
            }
        })
    }
}

fn on_wheel(tone: &Tone, x: f64, y: f64) -> Tone {
    let (h, away) = wheel_at(x, y);
    // In the dark, one wouldn't see any difference.
    let b = if tone.hsb.b < 0.02 { 1.0 } else { tone.hsb.b };
    tone.with_hsb(Hsb {
        h,
        s: away.min(1.0),
        b,
    })
}

fn has_modifier(props: &[Prop]) -> bool {
    ["mod-ctrl", "mod-alt", "mod-meta"]
        .iter()
        .any(|m| has(props, m))
}

/// Which of them the pointer has pressed
#[derive(Default)]
pub struct Drag(Option<Surface>);

impl Drag {
    /// The color that it becomes, if the event is one of these
    pub fn event(
        &mut self,
        on: Surface,
        kind: &str,
        tone: &Tone,
        props: &[Prop],
    ) -> Option<(Answer, Told, Tone)> {
        let is_dragged = self.0 == Some(on);
        match kind {
            "pointerdown" if number(props, "button").unwrap_or(0.0) == 0.0 => {
                self.0 = Some(on);
                Some((Answer::Capture, Told::Input, on.at(tone, props)))
            }
            "pointermove" if is_dragged => Some((Answer::Yes, Told::Input, on.at(tone, props))),
            "pointerup" if is_dragged => {
                self.0 = None;
                Some((Answer::Yes, Told::Change, *tone))
            }
            "keydown" => Some((Answer::Yes, Told::Change, on.key(tone, props)?)),
            _ => None,
        }
    }
}

/// The props that say that one can use it
fn usable(look: &Look, class: String, events: &str) -> Vec<Prop> {
    let faint = if look.is_disabled { "opacity-50" } else { "" };
    let class = format!("{class} {faint} {}", look.class);
    let mut props = vec![val("class", class), val("label", look.label)];
    if !look.is_disabled {
        props.extend([
            val("events", events),
            flag("focusable"),
            flag("focus-enter"),
        ]);
    }
    props
}

/// How many stops the gradient of a slider needs. Between them, everything but the hue changes in a straight line.
fn stops(channel: Channel) -> usize {
    if channel == Channel::Hue { 7 } else { 2 }
}

/// All colors that a slider goes through, as CSS writes it
fn gradient(tone: &Tone, channel: Channel, is_vertical: bool) -> String {
    let last = stops(channel) - 1;
    let colors = (0..=last).map(|i| {
        let color = tone.moved(channel, i as f64 / last as f64).color;
        match channel {
            Channel::Alpha => color.hex(),
            _ => color.with_alpha(1.0).hex(),
        }
    });
    let to = if is_vertical { "top" } else { "right" };
    let colors: Vec<String> = colors.collect();
    format!("linear-gradient(to {to}, {})", colors.join(", "))
}

/// A slider that shows which color there is at each place
pub fn slider(
    pictures: &mut Pictures,
    out: &SharedOut,
    tone: &Tone,
    channel: Channel,
    is_vertical: bool,
    look: &Look,
) -> Drawn {
    let class = match is_vertical {
        true => "relative w-4 h-40 shrink-0 rounded-full rounded-always border border-line-faint",
        false => {
            "relative h-4 w-full shrink-0 rounded-full rounded-always border border-line-faint"
        }
    };
    let mut props = usable(look, class.to_owned(), DRAGGED);
    // Squares can only be seen where the opacity is chosen.
    if channel == Channel::Alpha {
        let (width, height) = if is_vertical { (16, 160) } else { (232, 16) };
        let image = pictures.get(out, "checker", || {
            picture(width, height, |x, y| checker(x, y).bytes())
        });
        props.push(image);
    }
    let gradient = gradient(tone, channel, is_vertical);
    let fill = Part::new("view", format!("{}-fill", look.id), |id, page| {
        let class =
            "absolute left-0 top-0 w-full h-full rounded-full rounded-always pointer-events-none";
        let props = [val("class", class), val("background-gradient", gradient)];
        page.put("view", id, &props);
    });
    // The knob is somewhere on this, so nobody has to know how long the slider is.
    let (rail, knob, side) = match is_vertical {
        true => ("top-2 bottom-2 left-0 w-full", "left-1/2", "top"),
        false => ("left-2 right-2 top-0 h-full", "top-1/2", "left"),
    };
    let value = tone.value(channel).clamp(0.0, 1.0);
    let value = if is_vertical { 1.0 - value } else { value };
    let rail = Part::new("view", format!("{}-rail", look.id), |id, page| {
        let class = format!("absolute {rail} pointer-events-none");
        page.view(id, &class, |page| {
            let class = format!(
                "absolute {knob} ml-[-8px] mt-[-8px] w-4 h-4 rounded-full rounded-always border-2 \
                 border-white shadow-md pointer-events-none"
            );
            let props = [val("class", class), val(side, percent(value))];
            page.put("view", &format!("{}-knob", look.id), &props);
        });
    });
    (props, vec![fill, rail])
}

pub fn wheel(pictures: &mut Pictures, out: &SharedOut, tone: &Tone, look: &Look) -> Drawn {
    let image = pictures.get(out, "wheel", || wheel_picture(WHEEL as usize * 2));
    let class =
        format!("relative w-[{WHEEL}px] h-[{WHEEL}px] shrink-0 rounded-full rounded-always");
    let mut props = usable(look, class, DRAGGED);
    props.push(image);
    let dark = Part::new("view", format!("{}-dark", look.id), |id, page| {
        let class = "absolute left-0 top-0 w-full h-full rounded-full rounded-always bg-black \
                     pointer-events-none";
        let opacity = format!("{:.3}", 1.0 - tone.hsb.b);
        page.put("view", id, &[val("class", class), val("opacity", opacity)]);
    });
    let (sin, cos) = tone.hsb.h.to_radians().sin_cos();
    let at = |part: f64| f64::midpoint(1.0, part * tone.hsb.s);
    let knob = knob(look, tone, (at(cos), at(sin)));
    (props, vec![dark, knob])
}

fn knob(look: &Look, tone: &Tone, (x, y): (f64, f64)) -> Part {
    Part::new("view", format!("{}-knob", look.id), |id, page| {
        let class = "absolute ml-[-9px] mt-[-9px] w-[18px] h-[18px] rounded-full rounded-always \
                     border-2 border-white shadow-md \
                     pointer-events-none";
        let props = [
            val("class", class),
            val("background-color", tone.color.with_alpha(1.0).hex()),
            val("left", percent(x)),
            val("top", percent(y)),
        ];
        page.put("view", id, &props);
    })
}

pub fn spectrum(pictures: &mut Pictures, out: &SharedOut, tone: &Tone, look: &Look) -> Drawn {
    const SIZE: (usize, usize) = (464, 392);
    let image = pictures.get(out, "spectrum", || {
        let (width, height) = (SIZE.0 as f64, SIZE.1 as f64);
        picture(SIZE.0, SIZE.1, |x, y| {
            let hsb = spectrum_at((x as f64 + 0.5) / width, (y as f64 + 0.5) / height);
            hsb.color().bytes()
        })
    });
    let class = "relative w-[232px] h-[196px] shrink-0 rounded-lg";
    let mut props = usable(look, class.to_owned(), DRAGGED);
    props.extend([val("cursor", "crosshair"), image]);
    let (x, y, is_there) = on_spectrum(tone.hsb);
    let knob = is_there.then(|| knob(look, tone, (x, y)));
    (props, knob.into_iter().collect())
}

// -- Crayons ------------------------------------------------------------------------

/// All of them, in the size that they have. The one with this color is taken out a bit.
pub fn crayons(
    pictures: &mut Pictures,
    out: &SharedOut,
    saved: &Saved,
    tone: &Tone,
    look: &Look,
) -> Drawn {
    let red = crayons::pictures();
    let (width, height) = crayons::size();
    let chosen = crayons::of(tone.color);
    let mut all = Vec::new();
    for i in 0..crayons::ALL.len() {
        let stage = crayons::stage(saved.uses(i));
        let Some(red) = red.get(stage) else {
            continue;
        };
        let name = format!("crayon-{i}-{stage}");
        let image = pictures.get(out, &name, || crayons::tint(red, crayons::color(i)));
        let wide = crayons::HEIGHT * f64::from(red.width) / f64::from(red.height);
        let (x, y) = crayons::place(i);
        let lift = if chosen == Some(i) {
            crayons::LIFT
        } else {
            0.0
        };
        let class = "absolute pointer-events-none transition-transform duration-150";
        all.push([
            val("class", class),
            val("left", px(x + (crayons::APART - wide) / 2.0)),
            val("top", px(y)),
            val("width", px(wide)),
            val("height", px(crayons::HEIGHT)),
            val("translate-y", px(-lift)),
            image,
        ]);
    }
    // Each row is a layer, so that it throws a shadow on those behind it, but not on what is around them.
    let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
    let rows = Part::new("layer", format!("{}-rows", look.id), |id, page| {
        page.put_with("layer", id, &[val("class", class)], |page| {
            for (row, crayons) in all.chunks(crayons::IN_ROW).enumerate() {
                let mut props = vec![val("class", class)];
                if row > 0 {
                    props.push(val("drop-shadow", "atop 0 0 12px black"));
                }
                let row_id = format!("{}-row-{row}", look.id);
                page.put_with("layer", &row_id, &props, |page| {
                    for (i, props) in crayons.iter().enumerate() {
                        let i = row * crayons::IN_ROW + i;
                        page.put("view", &format!("{}-{i}", look.id), props);
                    }
                });
            }
        });
    });
    let class = "relative shrink-0 rounded-b-md overflow-clip".to_owned();
    let events = "pointerdown,pointermove,pointerleave,keydown";
    let mut props = usable(look, class, events);
    props.extend([val("width", px(width)), val("height", px(height))]);
    (props, vec![rows])
}

/// The one that the pointer is on
pub fn crayon_at(props: &[Prop], saved: &Saved) -> Option<usize> {
    let (x, y) = number(props, "x").zip(number(props, "y"))?;
    crayons::at(x, y, |c| saved.uses(c))
}

/// The color of the crayon that someone takes
pub fn take_crayon(kind: &str, props: &[Prop], tone: &Tone, cx: &mut Cx) -> Option<Tone> {
    let held = crayons::of(tone.color);
    let crayon = match kind {
        "pointerdown" if number(props, "button").unwrap_or(0.0) == 0.0 => {
            crayon_at(props, &cx.saved)?
        }
        "keydown" if !has_modifier(props) => {
            crayons::step(held.unwrap_or(0), get(props, "key").unwrap_or_default())?
        }
        _ => return None,
    };
    // Holding it isn't drawing with it.
    if held != Some(crayon) {
        cx.saved.wear(crayon);
    }
    Some(tone.with(crayons::color(crayon).with_alpha(tone.color.a)))
}

// -- Swatches -----------------------------------------------------------------------

/// Small squares with colors, one after the other
pub fn swatches(
    id: &str,
    colors: &[Color],
    tone: &Tone,
    size: &str,
    is_disabled: bool,
) -> Vec<Part> {
    let current = tone.color.hex();
    let draw = |(i, color): (usize, &Color)| {
        let ring = if color.hex() == current {
            "ring-2 ring-accent"
        } else {
            ""
        };
        let class = format!("{size} shrink-0 rounded-sm border border-line {ring}");
        let mut props = vec![
            val("class", class),
            val("background-color", color.hex()),
            val("label", color.hex()),
        ];
        if !is_disabled {
            props.extend([val("events", "pointerdown"), val("cursor", "pointer")]);
        }
        Part::new("view", format!("{id}-{i}"), |id, page| {
            page.put("view", id, &props)
        })
    };
    colors.iter().enumerate().map(draw).collect()
}

/// What holds them, so that keys go to one after the other
pub fn swatches_root(look: &Look) -> Vec<Prop> {
    let class = "flex-row flex-wrap content-start items-start gap-1 p-0.5".to_owned();
    usable(look, class, "keydown")
}

/// Which one an arrow key goes to, if there are so many in a row
pub fn step_swatch(colors: &[Color], tone: &Tone, columns: usize, props: &[Prop]) -> Option<Color> {
    if has_modifier(props) {
        return None;
    }
    let current = tone.color.hex();
    let by = |forward: bool, steps: usize| {
        let Some(at) = colors.iter().position(|c| c.hex() == current) else {
            return Some(0);
        };
        if forward {
            Some(at + steps)
        } else {
            at.checked_sub(steps)
        }
    };
    let next = match get(props, "key")? {
        "ArrowLeft" => by(false, 1),
        "ArrowRight" => by(true, 1),
        "ArrowUp" => by(false, columns),
        "ArrowDown" => by(true, columns),
        _ => None,
    };
    colors.get(next?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(text: &str) -> Tone {
        Color::parse(text).unwrap().into()
    }

    fn at(x: f64, y: f64, width: f64, height: f64) -> [Prop; 4] {
        [("x", x), ("y", y), ("width", width), ("height", height)]
            .map(|(name, value)| val(name, value.to_string()))
    }

    #[test]
    fn hues_are_where_they_are_drawn() {
        let picture = wheel_picture(200);
        let pixel = |x: usize, y: usize| {
            let i = (y * 200 + x) * 4;
            [0, 1, 2, 3].map(|c| picture.rgba[i + c])
        };
        assert_eq!(pixel(0, 0)[3], 0);
        let [r, g, b, a] = pixel(198, 100);
        assert!(
            r == 255 && g < 6 && b < 6 && a == 255,
            "red is at the right"
        );
        let [r, g, b, _] = pixel(100, 100);
        assert!(r > 250 && g > 250 && b > 250);
        assert_eq!(wheel_at(0.0, 0.5), (90.0, 0.5));
        // The same, however large it is shown
        for size in [50.0, 300.0] {
            let red = Surface::Wheel.at(&tone("#ffffff80"), &at(size, size / 2.0, size, size));
            assert_eq!(red.color.hex(), "#ff000080");
        }
    }

    #[test]
    fn a_spectrum() {
        let hex = |x, y| spectrum_at(x, y).color().hex();
        assert_eq!(hex(0.0, 0.0), "#ffffff");
        assert_eq!(hex(0.0, 0.5), "#ff0000");
        assert_eq!(hex(0.7, 1.0), "#000000");
        assert_eq!(hex(9.0, 9.0), "#000000");
        for (x, y) in [(0.2, 0.3), (0.9, 0.8), (0.5, 0.5)] {
            let (u, v, is_there) = on_spectrum(spectrum_at(x, y));
            assert!((u - x).abs() < 1e-6 && (v - y).abs() < 1e-6 && is_there);
        }
        assert!(!on_spectrum(tone("#808080").hsb).2);
    }

    #[test]
    fn sliders_lie_or_stand() {
        let of = |is_vertical, props: &[Prop]| {
            let slider = Surface::Slider {
                channel: Channel::Red,
                is_vertical,
            };
            slider.at(&tone("#000000"), props).color.hex()
        };
        assert_eq!(of(false, &at(109.0, 3.0, 118.0, 16.0)), "#ff0000");
        assert_eq!(of(false, &at(0.0, 3.0, 118.0, 16.0)), "#000000");
        assert_eq!(of(true, &at(3.0, 9.0, 16.0, 118.0)), "#ff0000");
        assert_eq!(of(true, &at(3.0, 118.0, 16.0, 118.0)), "#000000");
    }

    #[test]
    fn gradients() {
        let of = |text: &str, channel| gradient(&tone(text), channel, false);
        let hue = "linear-gradient(to right, #ff0000, #ffff00, #00ff00, #00ffff, #0000ff, #ff00ff, #ff0000)";
        assert_eq!(of("#00ff0080", Channel::Hue), hue);
        let red = "linear-gradient(to right, #003366, #ff3366)";
        assert_eq!(of("#ff3366", Channel::Red), red);
        let alpha = "linear-gradient(to top, #ff336600, #ff3366)";
        assert_eq!(gradient(&tone("#ff3366"), Channel::Alpha, true), alpha);
        // In the middle, it really is what is halfway between the ends.
        for channel in [
            Channel::Saturation,
            Channel::Brightness,
            Channel::Cyan,
            Channel::Black,
        ] {
            let at = |part: f64| tone("#cc6633").moved(channel, part).color;
            let (from, half, to) = (at(0.0), at(0.5), at(1.0));
            assert!(
                (f64::midpoint(from.r, to.r) - half.r).abs() < 1e-6,
                "{channel:?}"
            );
            assert!(
                (f64::midpoint(from.g, to.g) - half.g).abs() < 1e-6,
                "{channel:?}"
            );
        }
    }

    #[test]
    fn from_swatch_to_swatch() {
        let colors = ["#111111", "#222222", "#333333", "#444444"];
        let colors = colors.map(|c| Color::parse(c).unwrap());
        let go = |from: &str, key: &str| {
            let next = step_swatch(&colors, &tone(from), 2, &[val("key", key)]);
            next.map(Color::hex)
        };
        assert_eq!(go("#111111", "ArrowRight").as_deref(), Some("#222222"));
        assert_eq!(go("#111111", "ArrowDown").as_deref(), Some("#333333"));
        assert_eq!(go("#ffffff", "ArrowDown").as_deref(), Some("#111111"));
        assert_eq!(go("#444444", "ArrowRight"), None);
        assert_eq!(go("#111111", "ArrowUp"), None);
    }
}
