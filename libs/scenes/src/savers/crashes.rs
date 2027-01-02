//! The screens that one saw when a computer had given up, in the manner of several systems
//!
//! What people were told is translated. What programmers read has always been in English, so that is still so.

use tiny_skia::PathBuilder;

use super::{Ask, Now, Saver, Speech};
use crate::draw::{Ink, Sheet, hex, put};
use crate::noise::Chance;
use crate::text::{Font, Line};

enum Words {
    /// As it is, with its spaces
    Raw(&'static str),
    Say(&'static str),
    /// With what is put in
    With(&'static str, &'static str, &'static str),
    /// One thing of a list
    Item(&'static str),
    /// Two buttons
    Either(&'static str, &'static str),
    /// In other languages. What is in the one that has just been said isn't there twice.
    Also(&'static [&'static str]),
}

use Words::{Also, Either, Item, Raw, Say, With};

/// A name in a box
const HEAD: &str = " BYO/OS ";
const FACE: &str = ":(";
/// What the code of an error is replaced with that counts up
const PERCENT: &str = "percent";

struct Page {
    back: u32,
    ink: u32,
    font: Font,
    /// How many lines there are from top to bottom
    lines: f32,
    /// How wide its text is at most, as a part of its size
    wide: f32,
    /// In the middle, or from the upper corner
    is_middle: bool,
    /// It waits for a key, which nobody presses.
    waits: bool,
    text: &'static [Words],
}

const PAGES: [Page; 9] = [
    Page {
        back: 0x0000a8,
        ink: 0xffffff,
        font: Font::Mono,
        lines: 21.0,
        wide: 36.0,
        is_middle: true,
        waits: true,
        text: &[
            Raw(HEAD),
            Raw(""),
            // Translators: A joke about screens of old systems that had crashed. They said that an error has occurred
            With(
                tr_later!(
                    "A screen saver has occurred at {address}. The current application will not be terminated."
                ),
                "address",
                "0028:C0FFEE00",
            ),
            Raw(""),
            Item(tr_later!(
                "Press any key to go back to what you were doing."
            )),
            Item(tr_later!("Press Ctrl+Alt+Del to feel something.")),
            Raw(""),
            Say(tr_later!("Press any key to continue")),
        ],
    },
    Page {
        back: 0x0078d7,
        ink: 0xffffff,
        font: Font::Round,
        lines: 22.0,
        wide: 30.0,
        is_middle: false,
        waits: false,
        text: &[
            Raw(""),
            Raw(""),
            Raw(FACE),
            Raw(""),
            // Translators: A joke about screens of systems that have crashed
            Say(tr_later!(
                "Your PC ran into a problem that it couldn’t handle, and now it needs a hug."
            )),
            Raw(""),
            With(tr_later!("{percent}% complete"), PERCENT, ""),
            Raw(""),
            With(
                tr_later!(
                    "If you want to know more, you can search online later for this error: {error}"
                ),
                "error",
                "NOT_ACTUALLY_AN_ERROR",
            ),
        ],
    },
    Page {
        back: 0x000000,
        ink: 0xff2020,
        font: Font::Mono,
        lines: 26.0,
        wide: 42.0,
        is_middle: true,
        waits: false,
        text: &[
            // Translators: What an old system said when it had crashed
            Say(tr_later!(
                "Software failure. Press the left mouse button to continue."
            )),
            Raw(""),
            Raw("Meditation #00000004.0000CAFE"),
        ],
    },
    Page {
        back: 0x000000,
        ink: 0xd8d8d8,
        font: Font::Mono,
        lines: 38.0,
        wide: 60.0,
        is_middle: false,
        waits: false,
        text: &[
            Raw("[    0.000000] Linux version 2.6.byo (root@localhost) #1 SMP"),
            Raw("[    0.131072] BUG: unable to handle kernel boredom at 0000000000000042"),
            Raw("[    0.131080] IP: [<ffffffff810c0de5>] look_out_of_window+0x2a/0x1f0"),
            Raw("[    0.131093] Oops: 0002 [#1] PREEMPT SMP"),
            Raw("[    0.131101] CPU: 0 PID: 1 Comm: init Not tainted, just tired"),
            Raw("[    0.131117] Call Trace:"),
            Raw("[    0.131121]  [<ffffffff8107beef>] ? count_sheep+0x80/0x80"),
            Raw("[    0.131126]  [<ffffffff810face0>] make_tea+0x1e/0x30"),
            Raw("[    0.131131]  [<ffffffff8100b1e5>] wait_for_human+0xff/0x100"),
            Raw("[    0.131140] Code: 48 65 6c 6c 6f 20 74 68 65 72 65 21"),
            Raw("[    0.131152] ---[ end trace 7e57ab1e0ff1ce ]---"),
            Raw("[    0.131160] Kernel panic - not syncing: Attempted to take a nap!"),
        ],
    },
    Page {
        back: 0x3a3a3c,
        ink: 0xffffff,
        font: Font::Round,
        lines: 24.0,
        wide: 27.0,
        is_middle: true,
        waits: false,
        text: &[
            // Translators: A joke about a system that said this about the computer and its power button
            Say(tr_later!(
                "You need to restart your afternoon. Hold down the power nap for several minutes, or press the snooze button."
            )),
            Also(&[
                "Veuillez redémarrer votre après-midi.",
                "Sie müssen Ihren Nachmittag neu starten.",
                "Debe reiniciar la tarde.",
                "午後を再起動する必要があります。",
            ]),
        ],
    },
    Page {
        back: 0x000000,
        ink: 0xc8c8c8,
        font: Font::Mono,
        lines: 30.0,
        wide: 44.0,
        is_middle: false,
        waits: true,
        text: &[
            Raw("BYO-DOS"),
            Raw(""),
            Raw("C:\\>dir *.fun"),
            Raw(""),
            // Translators: What an old system with disks said. Use the words that it had in your language, if you know them
            Say(tr_later!("File not found")),
            Raw(""),
            Raw("C:\\>work"),
            With(tr_later!("Not ready reading drive {drive}"), "drive", "A"),
            // Translators: What an old system asked if a disk couldn't be read. Use the words that it had in your language
            Say(tr_later!("Abort, Retry, Fail?")),
            Raw(""),
            Say(tr_later!("Not ready reading human")),
            // Translators: The same question as “Abort, Retry, Fail?”, but the last thing that one can choose is a coffee
            Say(tr_later!("Abort, Retry, Coffee?")),
        ],
    },
    Page {
        back: 0x1d2b53,
        ink: 0x9fb4ff,
        font: Font::Mono,
        lines: 25.0,
        wide: 40.0,
        is_middle: false,
        waits: true,
        text: &[
            Raw(""),
            Raw("     **** BYO 64 BASIC V2 ****"),
            Raw(""),
            Raw("  64K RAM SYSTEM  38911 BASIC BYTES FREE"),
            Raw(""),
            Raw(" READY."),
            Raw(" 10 PRINT \"GO OUTSIDE \";"),
            Raw(" 20 GOTO 10"),
            Raw(" RUN"),
            Raw(" GO OUTSIDE GO OUTSIDE GO OUTSIDE"),
            Raw(" GO OUTSIDE GO OUTSIDE GO OUTSIDE"),
            Raw(" GO OUTSIDE GO OUTSI"),
            Raw(" BREAK IN 10"),
            Raw(" READY."),
            Raw(" "),
        ],
    },
    Page {
        back: 0x003c3c,
        ink: 0x7dffb0,
        font: Font::Mono,
        lines: 30.0,
        wide: 44.0,
        is_middle: false,
        waits: true,
        text: &[
            Raw(""),
            Raw(" PANIC: cpu 0: nobody at keyboard, and it’s quiet"),
            Raw(""),
            Raw(" syncing thoughts... 12 7 3 1 done"),
            Raw(" dumping to dev 1b, offset 1337"),
            Raw(" dump succeeded, whatever that means"),
            Raw(""),
            Raw(" >> boot -flags dream"),
            Raw(""),
            Raw(" rebooting... rebooting... maybe later"),
            Raw(""),
            Raw(" ok "),
        ],
    },
    Page {
        back: 0xffffff,
        ink: 0x000000,
        font: Font::Pixel,
        lines: 26.0,
        wide: 22.0,
        is_middle: true,
        waits: false,
        text: &[
            // Translators: A joke about an old system that said the same about an error
            Say(tr_later!("Sorry, a system smile occurred.")),
            Raw(""),
            With(
                tr_later!("Error type {number}: nobody is here"),
                "number",
                "1",
            ),
            Raw(""),
            Either(tr_later!("verb", "Restart"), tr_later!("verb", "Resume")),
        ],
    },
];

pub struct Crashes {
    seed: u64,
    /// How long each is shown
    stay: f32,
    speech: Speech,
}

impl Crashes {
    pub fn new(ask: &Ask) -> Self {
        Self {
            seed: ask.seed,
            stay: ask.number("seconds"),
            speech: ask.speech(),
        }
    }

    /// The lines of a page, where a size is 1
    fn lines(&mut self, page: &Page, percent: u32, width: f32) -> Vec<Line> {
        let (speech, font) = (&mut self.speech, page.font);
        let mut all: Vec<Line> = Vec::new();
        let mut first = String::new();
        for words in page.text {
            match words {
                Raw(text) => all.push(speech.writing.line(text, font)),
                Say(text) => {
                    first = speech.text(text);
                    all.extend(speech.say(text, &[], font, Some(width)).iter().cloned());
                }
                With(text, name, value) => {
                    let value = match *name {
                        PERCENT => percent.to_string(),
                        _ => (*value).to_owned(),
                    };
                    let lines = speech.say(text, &[(name, value)], font, Some(width));
                    all.extend(lines.iter().cloned());
                }
                Item(text) => {
                    let dot = speech.writing.line("*  ", font);
                    let lines = speech.say(text, &[], font, Some(width - dot.wide));
                    for (i, line) in lines.iter().enumerate() {
                        all.push(beside(&dot, line, i == 0));
                    }
                }
                Either(one, other) => {
                    let text = format!("[ {} ]      [ {} ]", speech.text(one), speech.text(other));
                    let lines = speech.writing.lines(&text, font, None);
                    all.extend(lines.iter().flat_map(|l| l.iter().cloned()));
                }
                Also(others) => {
                    // Long words tell that it is the same language.
                    let is_same = |text: &str| {
                        text.split(' ').any(|w| {
                            let word = w.trim_end_matches('.');
                            word.chars().count() > 5 && first.contains(word)
                        })
                    };
                    for text in others.iter().filter(|t| !is_same(t)) {
                        if let Some(lines) = speech.writing.lines(text, font, Some(width)) {
                            all.push(Line::default());
                            all.extend(lines.iter().cloned());
                        }
                    }
                }
            }
        }
        all
    }
}

/// A line next to the mark of a list, which only the first one has
fn beside(mark: &Line, line: &Line, is_first: bool) -> Line {
    let mut mark = mark.clone();
    if line.is_rtl {
        let wide = mark.wide;
        mark.parts.reverse();
        mark.parts
            .iter_mut()
            .for_each(|p| p.x = wide - p.x - p.wide);
    }
    let mark = &mark;
    let (left, right) = match line.is_rtl {
        true => (line, mark),
        false => (mark, line),
    };
    let mut all = Line {
        wide: left.wide + right.wide,
        ..line.clone()
    };
    let moved = right.parts.iter().cloned().map(|mut part| {
        part.x += left.wide;
        part
    });
    all.parts = left.parts.iter().cloned().chain(moved).collect();
    if !is_first {
        let marks = mark.parts.len();
        let from = if line.is_rtl {
            all.parts.len() - marks
        } else {
            0
        };
        all.parts[from..from + marks]
            .iter_mut()
            .for_each(|p| p.shape = None);
    }
    all
}

impl Saver for Crashes {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let number = (now.time / self.stay) as usize;
        let t = now.time % self.stay;
        let mut chance = Chance::new(self.seed ^ (number / PAGES.len()) as u64);
        let mut order: Vec<_> = (0..PAGES.len()).collect();
        chance.shuffle(&mut order);
        let page = &PAGES[order[number % PAGES.len()]];
        let (back, ink) = (hex(page.back), hex(page.ink));
        sheet.clear(back);
        if t < 0.35 {
            return sheet.clear([0.0; 3]);
        }
        let percent = ((t - 0.5) * 11.0).clamp(0.0, 100.0) as u32;
        // So large that all of it fits. Text that people read goes on in the next line.
        let mut size = (h / page.lines * 0.84).min(w / 24.0);
        let (mut all, mut long);
        loop {
            all = self.lines(page, percent, page.wide.min(w * 0.90 / size));
            long = all.iter().map(|l| l.wide).fold(1.0, f32::max);
            let high = all.len() as f32 * size / 0.84;
            if size < 1.0 || (long * size <= w * 0.94 && high <= h * 0.90) {
                break;
            }
            size *= 0.92;
        }
        let line = size / 0.84;
        let high = all.len() as f32 * line;
        let top = if page.is_middle {
            (h - high) / 2.0
        } else {
            h * 0.045
        };
        let (left, right) = match page.is_middle {
            true => ((w - long * size) / 2.0, (w + long * size) / 2.0),
            false => (w * 0.03, w * 0.97),
        };
        let is_framed = page.ink == 0xff2020;
        let top = if is_framed { h * 0.03 + line } else { top };
        let is_rtl = all.iter().any(|l| l.is_rtl);
        // Typed a few characters after the other, where that fits
        let is_slow = !page.is_middle && page.font == Font::Mono;
        let mut count = if is_slow {
            ((t - 0.4) * 190.0) as usize
        } else {
            usize::MAX
        };
        for (i, words) in all.iter().enumerate() {
            let y = top + (i as f32 + 0.8) * line;
            let is_raw = |text: &str| {
                page.text
                    .get(i)
                    .is_some_and(|w| matches!(w, Raw(t) if *t == text))
            };
            let (is_head, is_face) = (is_raw(HEAD), is_raw(FACE));
            let size = if is_face { size * 4.0 } else { size };
            let wide = words.wide * size;
            let x = match () {
                () if is_head || is_framed => (w - wide) / 2.0,
                // What programmers read stays at the left.
                () if words.is_rtl || (is_rtl && !is_slow) => right - wide,
                () => left,
            };
            if is_head {
                let light = Ink::plain(hex(0xaaaaaa), 1.0);
                sheet.rect(x, y - size, wide, size * 1.3, &light);
            }
            if let Some(path) = words.shape(count) {
                let color = if is_head { back } else { ink };
                let lift = if is_face { size * 0.15 } else { 0.0 };
                sheet.place(&path, &Ink::plain(color, 1.0), put(x, y + lift, 0.0, size));
            }
            let is_last = i + 1 == all.len();
            if is_last
                && page.waits
                && count >= words.parts.len()
                && (now.time * 1.6).fract() >= 0.5
            {
                let x = if words.is_rtl {
                    x - size * 0.9
                } else {
                    x + wide + size * 0.3
                };
                sheet.rect(
                    x,
                    y + size * 0.05,
                    size * 0.6,
                    size * 0.1,
                    &Ink::plain(ink, 1.0),
                );
            }
            if count <= words.parts.len() {
                break;
            }
            count -= (words.parts.len() + 6).min(count);
        }
        if is_framed && (now.time * 1.1).fract() < 0.6 {
            let thick = line * 0.35;
            let (x, y, high) = (w * 0.02, h * 0.03, high + line * 2.0);
            for (x, y, w, h) in [
                (x, y, w * 0.96, thick),
                (x, y + high - thick, w * 0.96, thick),
                (x, y, thick, high),
                (w * 0.98 - thick, y, thick, high),
            ] {
                sheet.rect(x, y, w, h, &Ink::plain(ink, 1.0));
            }
        }
        if page.back == 0xffffff {
            smile(sheet, (long * size, high), line, is_rtl);
        }
    }
}

/// A box around it, and a bomb that was never lit
fn smile(sheet: &mut Sheet, (wide, high): (f32, f32), line: f32, is_rtl: bool) {
    let (w, h) = sheet.size();
    let (bw, bh) = (wide + line * 7.0, high + line * 3.0);
    let (x, y) = ((w - bw) / 2.0, (h - bh) / 2.0);
    let ink = Ink::plain([0.0; 3], 1.0).sharp();
    let thin = (h / 400.0).max(1.0).round();
    for inset in [0.0, thin * 3.0] {
        let much = if inset == 0.0 { thin } else { thin * 2.0 };
        let (x, y, bw, bh) = (x + inset, y + inset, bw - inset * 2.0, bh - inset * 2.0);
        for (x, y, w, h) in [
            (x, y, bw, much),
            (x, y + bh - much, bw, much),
            (x, y, much, bh),
            (x + bw - much, y, much, bh),
        ] {
            sheet.rect(x, y, w, h, &ink);
        }
    }
    let bx = if is_rtl {
        x + bw - line * 1.9
    } else {
        x + line * 1.9
    };
    let (by, r) = (y + line * 2.4, line * 0.62);
    sheet.circle(bx, by, r, &Ink::plain([0.0; 3], 1.0));
    sheet.circle(
        bx - r * 0.35,
        by - r * 0.35,
        r * 0.18,
        &Ink::plain([1.0; 3], 1.0),
    );
    sheet.line(
        (bx + r * 0.5, by - r * 0.7),
        (bx + r * 1.0, by - r * 1.4),
        thin * 1.6,
        &Ink::plain([0.0; 3], 1.0),
    );
    // It wears a smile.
    let mut smile = PathBuilder::new();
    smile.move_to(bx - r * 0.35, by + r * 0.2);
    smile.quad_to(bx, by + r * 0.65, bx + r * 0.35, by + r * 0.2);
    if let Some(smile) = smile.finish() {
        sheet.stroke(&smile, &Ink::plain([1.0; 3], 1.0), thin * 1.2);
    }
}
