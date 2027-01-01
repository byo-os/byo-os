//! What it looks like: the wallpaper with the time, and whoever may open it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::{tr, trc};

use crate::people::Person;
use crate::ways::Way;
use crate::{Mode, Screen};

/// What everything else is in. The compositor shows nothing outside of it.
pub fn root(n: u64, mode: &Mode, screen: &Screen, page: &mut Page) {
    let kind = screen.kind();
    let class = "absolute left-0 top-0 w-full h-full bg-zinc-900 overflow-clip";
    let mut props = vec![
        val("class", class),
        val("events", "resize,keydown"),
        flag("focusable"),
    ];
    if matches!(mode, Mode::Lock) {
        props.push(flag("focus-over"));
    }
    let on = screen.host().filter(|_| screen.is_mixed());
    props.extend(on.map(|s| val("screen", s.id.clone())));
    page.put_with(kind, &format!("screen-{n}"), &props, |page| {
        page.put("view", &format!("wall-{n}"), &wall(screen));
        page.view(
            &format!("all-{n}"),
            "absolute dir-auto left-0 top-0 w-full h-full flex-col items-center",
            |_| (),
        );
    });
}

pub fn wall(screen: &Screen) -> Vec<Prop> {
    let mut props = vec![val(
        "class",
        "absolute left-0 top-0 w-full h-full pointer-events-none",
    )];
    props.extend(screen.image.as_ref().map(|i| i.prop("background-image")));
    props
}

/// What is on another screen meanwhile: only the wallpaper, or nothing. A phone also has its clock, and one can go on there.
pub fn side(screen: &Screen, other: &byo::screens::Screen, page: &mut Page) {
    let kind = screen.kind();
    let id = side_id(other.key());
    let is_phone = other.is_phone() && screen.is_mixed();
    let events = match is_phone {
        true => "pointerdown, pointerup, pointercancel",
        false => "pointerdown",
    };
    let props = [
        val(
            "class",
            "absolute left-0 top-0 w-full h-full bg-zinc-900 overflow-clip",
        ),
        val("screen", other.id.clone()),
        val("events", events),
    ];
    page.put_with(kind, &id, &props, |page| {
        let area = (other.place.width, other.place.height);
        if screen.is_dark {
            return dark(screen, &format!("{id}-wall"), area, page);
        }
        let Some(image) = screen.image.as_ref() else {
            let class = "absolute left-0 top-0 w-full h-full bg-black";
            return page.view(&format!("{id}-wall"), class, |_| ());
        };
        // The picture has the proportions of the screen that it was made for.
        let mut props = vec![
            val("class", "absolute pointer-events-none"),
            image.prop("background-image"),
        ];
        props.extend(place(screen.proportions(), area));
        page.put("view", &format!("{id}-wall"), &props);
        if is_phone {
            crate::phone::side(screen, &id, page);
        }
    });
}

pub fn side_id(key: &str) -> String {
    format!("side-{key}")
}

/// Nothing but black, or the screen saver if there is one
fn dark(screen: &Screen, id: &str, area: (f64, f64), page: &mut Page) {
    let class = "absolute left-0 top-0 w-full h-full bg-black cursor-none overflow-clip";
    page.view(id, class, |page| {
        if let Some((buffer, width, height)) = &screen.saver {
            let mut props = vec![
                val("class", "absolute pointer-events-none cursor-none"),
                val("background-image", buffer.clone()),
            ];
            props.extend(place(width / height, area));
            page.put("view", &format!("{id}-saver"), &props);
        }
    });
}

/// Where a picture is so that it fills an area, and how large
fn place(proportions: f64, (width, height): (f64, f64)) -> [Prop; 4] {
    let (w, h) = covers(proportions, (width, height));
    [
        ("left", (width - w) / 2.0),
        ("top", (height - h) / 2.0),
        ("width", w),
        ("height", h),
    ]
    .map(|(name, v)| val(name, format!("{v:.1}")))
}

/// How large something with these proportions is if it fills all of an area
fn covers(proportions: f64, (width, height): (f64, f64)) -> (f64, f64) {
    match width >= height * proportions {
        true => (width, width / proportions),
        false => (height * proportions, height),
    }
}

pub fn avatar(screen: &Screen, person: &Person, id: &str, size: u32, page: &mut Page) {
    let class = format!(
        "w-[{size}px] h-[{size}px] rounded-full shrink-0 flex-row items-center justify-center overflow-clip border border-white/40"
    );
    match screen.known_face(person) {
        Some(face) => page.put(
            "view",
            id,
            &[val("class", class), face.prop("background-image")],
        ),
        None => page.view(id, &format!("{class} bg-accent"), |page| {
            let size = if size > 80 { "text-4xl" } else { "text-2xl" };
            page.text(
                &format!("{id}-initials"),
                &person.initials(),
                &format!("{size} font-semibold text-white"),
            );
        }),
    }
}

/// Everything besides the wallpaper
pub fn all(screen: &Screen) -> Vec<Part> {
    let n = screen.number;
    if screen.is_dark {
        return vec![Part::new("view", format!("dark-{n}"), |id, page| {
            dark(screen, id, screen.area, page);
        })];
    }
    if screen.is_phone() {
        return crate::phone::all(screen);
    }
    let (ink, faint) = match screen.is_bright {
        true => ("text-zinc-900", "text-zinc-700"),
        false => ("text-white", "text-white/70"),
    };
    let now = jiff::Zoned::now();
    let clock = Part::new("view", format!("clock-{n}"), |id, page| {
        page.view(
            id,
            "flex-col items-center gap-0 mt-[9vh] shrink-0",
            |page| {
                let day = byo_kit::formats::time(&now, "%A, %-d %B");
                page.text("day", &day, &format!("text-xl font-medium {ink}"));
                let time = byo_kit::formats::time(&now, "%H:%M");
                page.text(
                    "time",
                    &time,
                    &format!("text-[96px] leading-none font-semibold {ink}"),
                );
                note_card(screen, "note", page);
            },
        );
    });
    let space = Part::new("view", format!("space-{n}"), |id, page| {
        page.view(id, "flex-1", |_| ())
    });
    let who = match &screen.person {
        Some(person) => Part::new("view", format!("person-{n}"), |id, page| {
            one(screen, person, id, (ink, faint), page)
        }),
        None => Part::new("view", format!("people-{n}"), |id, page| {
            people(screen, id, (ink, faint), page)
        }),
    };
    let end = Part::new("view", format!("end-{n}"), |id, page| {
        let class = "w-full h-[13vh] min-h-20 shrink-0 flex-row items-end p-5 gap-2";
        end(screen, id, class, page)
    });
    vec![clock, space, who, end]
}

/// Plain text from somewhere else, of a length that leaves space for the rest
pub fn note(text: &str) -> String {
    let is_shown = |c: &char| *c == '\n' || !c.is_control();
    let text: String = text.trim().chars().filter(is_shown).take(500).collect();
    text.lines().take(8).collect::<Vec<_>>().join("\n")
}

/// What the owner says to whoever finds it
pub fn note_card(screen: &Screen, id: &str, page: &mut Page) {
    if screen.note.is_empty() {
        return;
    }
    let class = "mt-6 mx-6 max-w-[440px] px-5 py-3 rounded-2xl bg-black/50 items-center";
    page.view(id, class, |page| {
        page.text(
            &format!("{id}-text"),
            &screen.note,
            "text-base text-white text-center break-words",
        );
    });
}

fn one(screen: &Screen, person: &Person, id: &str, (ink, faint): (&str, &str), page: &mut Page) {
    page.view(id, "flex-col items-center gap-3", |page| {
        avatar(screen, person, "face", 88, page);
        page.text(
            "name",
            &person.name,
            &format!("text-lg font-semibold {ink}"),
        );
        if screen.way == Way::Pattern && !screen.is_ready {
            pattern(screen, page);
            message(screen, MESSAGE, (ink, faint), page);
            return other_ways(screen, page);
        }
        page.view(
            "answer-row",
            "h-9 flex-row items-center justify-center",
            |page| {
                if screen.is_ready {
                    let is_greeter = matches!(screen.mode, Mode::Greeter);
                    let open = if is_greeter {
                        tr!("Log In")
                    } else {
                        tr!("Unlock")
                    };
                    page.put(
                        "button",
                        &format!("ready-{}", screen.field),
                        &[val("label", open), val("variant", "primary")],
                    );
                    return;
                }
                let (hint, is_secret) = asked(screen);
                let mut props = vec![
                    val("placeholder", hint),
                    val("events", "change"),
                    val("spelling", "off"),
                    val("class", "w-60"),
                    flag("autofocus"),
                ];
                props.extend(is_secret.then(|| val("purpose", "password")));
                flag_if(&mut props, "disabled", screen.is_busy);
                page.put("text-field", &format!("answer-{}", screen.field), &props);
            },
        );
        message(screen, MESSAGE, (ink, faint), page);
        other_ways(screen, page);
    });
}

const MESSAGE: &str = "h-6 flex-row items-center justify-center";

/// What the field is for, and whether nobody should see what is in it
pub fn asked(screen: &Screen) -> (&str, bool) {
    match &screen.ask {
        _ if screen.way == Way::Pin => (tr!("PIN"), true),
        Some((text, is_secret)) => (text.trim().trim_end_matches(':'), *is_secret),
        None => (tr!("Password"), true),
    }
}

/// What was wrong, or else what one can do besides typing
pub fn message(screen: &Screen, class: &str, (ink, faint): (&str, &str), page: &mut Page) {
    page.view("message-row", class, |page| {
        let (text, color) = match &screen.message {
            (text, _) if text.is_empty() => (screen.hint(), faint),
            (text, true) => (&**text, ink),
            (text, false) => (&**text, faint),
        };
        page.text("message", text, &format!("text-sm text-center {color}"));
    });
}

pub fn pattern(screen: &Screen, page: &mut Page) {
    let colors = match screen.is_bright {
        true => ("bg-zinc-900/60", "bg-zinc-900"),
        false => ("bg-white/60", "bg-white"),
    };
    let id = format!("pattern-{}", screen.number);
    screen.pattern.draw(&id, colors, screen.is_busy, page);
}

/// Buttons for what else one can enter
pub fn other_ways(screen: &Screen, page: &mut Page) {
    if !matches!(screen.mode, Mode::Lock) || !screen.ways.has_others() || screen.is_ready {
        return;
    }
    let all = [
        (Way::Pin, tr!("Use PIN")),
        (Way::Pattern, tr!("Use Pattern")),
        (Way::Password, tr!("Use Password")),
        (Way::Face, tr!("Use Face")),
    ];
    // There is always space for it, so that nothing jumps.
    let class = "min-h-8 flex-row flex-wrap items-center justify-center gap-2";
    page.view("ways", class, |page| {
        for (way, label) in all {
            let is_used = way == screen.way || way == Way::Face && screen.is_looking();
            if is_used || way != Way::Password && !screen.allows(way) {
                continue;
            }
            let mut props = vec![val("label", label), val("size", "sm")];
            flag_if(&mut props, "disabled", screen.is_busy);
            page.put("button", &format!("use-{}", way.name()), &props);
        }
    });
}

pub fn people(screen: &Screen, id: &str, (ink, faint): (&str, &str), page: &mut Page) {
    page.view(id, "flex-col items-center gap-3", |page| {
        if screen.is_other || screen.people.is_empty() {
            page.text(
                "who-title",
                tr!("Log In"),
                &format!("text-lg font-semibold {ink}"),
            );
            let props = [
                val("placeholder", tr!("User name")),
                val("events", "change"),
                val("spelling", "off"),
                val("class", "w-60"),
                flag("autofocus"),
            ];
            page.put("text-field", "who", &props);
            page.view("who-space", "h-6", |_| ());
            return;
        }
        page.view(
            "everyone",
            "flex-row flex-wrap justify-center gap-4 max-w-[80vw]",
            |page| {
                for (i, person) in screen.people.iter().enumerate() {
                    let look = if screen.is_bright {
                        "hover:bg-black/10"
                    } else {
                        "hover:bg-white/15"
                    };
                    page.press(
                        &format!("one-{i}"),
                        &format!("w-32 flex-col items-center gap-2 p-3 rounded-2xl {look}"),
                        |page| {
                            avatar(screen, person, &format!("face-{i}"), 72, page);
                            page.text(
                                &format!("called-{i}"),
                                &person.name,
                                &format!("text-sm font-medium text-center w-full truncate {ink}"),
                            );
                        },
                    );
                }
            },
        );
        page.text("choose", tr!("Choose a user"), &format!("text-sm {faint}"));
    });
}

/// What is at the bottom
pub fn end(screen: &Screen, id: &str, class: &str, page: &mut Page) {
    page.view(id, class, |page| {
        let button = |id: &str, label: &str, icon: &str, page: &mut Page| {
            page.put(
                "button",
                id,
                &[
                    val("label", label),
                    val("icon", icon),
                    val("variant", "bubble"),
                ],
            );
        };
        let is_greeter = matches!(screen.mode, Mode::Greeter);
        if is_greeter && screen.person.is_some() | screen.is_other && screen.people.len() > 1 {
            page.put("button", "back", &[val("label", tr!("Switch User"))]);
        }
        if is_greeter && screen.person.is_none() && !screen.is_other && !screen.people.is_empty() {
            page.put("button", "other", &[val("label", tr!("Other User…"))]);
        }
        if is_greeter && screen.sessions.len() > 1 {
            let options: Vec<String> = screen
                .sessions
                .iter()
                .map(|s| format!("{}={}", s.id, s.name))
                .collect();
            let props = [
                val("options", options.join("\n")),
                val("value", &*screen.sessions[screen.session].id),
                val("class", "w-44"),
            ];
            page.put("select", "session", &props);
        }
        page.view("end-space", "flex-1", |_| ());
        let has_field = screen.asks_who()
            || screen.person.is_some() && !screen.is_ready && screen.way != Way::Pattern;
        if has_field && !screen.is_on_phone() {
            let label = match screen.wants_keys {
                true => tr!("Hide Keyboard"),
                false => tr!("Show Keyboard"),
            };
            let icon = "sf:keyboard fd:input-keyboard-virtual";
            button("screen-keys", label, icon, page);
        }
        button(
            "sleep-now",
            tr!("Sleep"),
            "sf:moon.fill fd:weather-clear-night",
            page,
        );
        if is_greeter {
            button(
                "restart",
                trc!("computer", "Restart"),
                "sf:arrow.clockwise fd:system-reboot",
                page,
            );
            button("off", tr!("Shut Down"), "sf:power fd:system-shutdown", page);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_cover_other_screens() {
        assert_eq!(covers(2.0, (100.0, 100.0)), (200.0, 100.0));
        assert_eq!(covers(1.0, (200.0, 100.0)), (200.0, 200.0));
    }
}
