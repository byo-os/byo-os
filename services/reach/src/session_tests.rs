//! Both sides of an input session, with a bad network in between.

use std::collections::BTreeSet;

use crate::codes;
use crate::receiver::{Act, Receiver};
use crate::sender::{LEASE, Sender};
use crate::testing::{Random, Way};
use crate::wire::LARGE;

struct Test {
    now: u64,
    here: Sender,
    there: Receiver,
    to: Way,
    back: Way,
    /// Everything that has happened there, and when
    acts: Vec<(u64, Act)>,
}

impl Test {
    fn new(seed: u64, loss: f64, delay: u64, jitter: u64) -> Self {
        Self {
            // The clocks of both have nothing to do with each other.
            now: 1_000_000,
            here: Sender::new(5, false, 1_000_000),
            there: Receiver::new(5, 1_000_000),
            to: Way::new(seed, loss, delay, jitter),
            back: Way::new(seed + 1, loss, delay, jitter),
            acts: Vec::new(),
        }
    }

    fn run(&mut self, time: u64) {
        for _ in 0..time {
            self.now += 1;
            let now = self.now;
            if let Some(data) = self.here.poll(now, LARGE) {
                self.to.send(data, now);
            }
            let mut acts = Vec::new();
            for data in self.to.arrived(now) {
                self.there.hear(&data, now, &mut acts);
            }
            self.there.tick(now, &mut acts);
            if let Some(data) = self.there.echo(now) {
                self.back.send(data, now);
            }
            for data in self.back.arrived(now) {
                self.here.hear(&data, now);
            }
            self.acts.extend(acts.into_iter().map(|a| (now, a)));
        }
    }

    fn key(&mut self, code: &str) {
        let key = code.trim_start_matches("Key").to_lowercase();
        assert!(self.here.key_down(code, 0, &key, &key, self.now), "{code}");
    }

    fn take(&mut self) -> Vec<Act> {
        self.acts.drain(..).map(|(_, a)| a).collect()
    }

    fn at(&self) -> (f64, f64) {
        self.acts
            .iter()
            .fold((0.0, 0.0), |(x, y), (_, act)| match act {
                Act::Move(dx, dy) => (x + dx, y + dy),
                _ => (x, y),
            })
    }
}

/// What is held after all of that, and whether each was pressed before it was let go of
fn held(acts: &[Act]) -> BTreeSet<String> {
    let mut held = BTreeSet::new();
    for act in acts {
        match act {
            Act::KeyDown {
                code, is_repeat, ..
            } => assert_eq!(held.insert((*code).to_owned()), !is_repeat, "{code}"),
            Act::KeyUp { code } => assert!(held.remove(*code), "{code}"),
            Act::Press(b) => assert!(held.insert(b.to_string())),
            Act::Release(b) => assert!(held.remove(&b.to_string())),
            _ => {}
        }
    }
    held
}

/// Presses and releases without those that a key makes by itself, in short
fn strokes(acts: &[Act]) -> Vec<String> {
    let all = acts.iter().filter_map(|act| match act {
        Act::KeyDown {
            code,
            is_repeat: false,
            ..
        } => Some(format!("+{code}")),
        Act::KeyUp { code } => Some(format!("-{code}")),
        Act::Press(b) => Some(format!("+{b}")),
        Act::Release(b) => Some(format!("-{b}")),
        Act::Text(text) => Some(format!("“{text}”")),
        _ => None,
    });
    all.collect()
}

#[test]
fn everything_happens_once_and_in_order() {
    let keys = ["KeyA", "KeyB", "ShiftLeft", "Enter", "ArrowUp", "Digit1"];
    for seed in 0..40 {
        let mut random = Random::new(seed + 100);
        let mut t = Test::new(seed, 0.3, 10, 40);
        let mut wanted = Vec::new();
        let (mut down, mut buttons) = (BTreeSet::new(), BTreeSet::new());
        let mut moved = (0.0, 0.0);
        for i in 0..150 {
            match random.below(5) {
                0 | 1 => {
                    let code = keys[random.below(keys.len() as u64) as usize];
                    if down.remove(code) {
                        assert!(t.here.key_up(code, t.now));
                        wanted.push(format!("-{code}"));
                    } else {
                        t.key(code);
                        down.insert(code);
                        wanted.push(format!("+{code}"));
                    }
                }
                2 => {
                    let button = random.below(3) as u8;
                    if buttons.remove(&button) {
                        assert!(t.here.release(button, t.now));
                        wanted.push(format!("-{button}"));
                    } else {
                        assert!(t.here.press(button, t.now));
                        buttons.insert(button);
                        wanted.push(format!("+{button}"));
                    }
                }
                3 => {
                    assert!(t.here.text(&i.to_string(), t.now));
                    wanted.push(format!("“{i}”"));
                }
                _ => {
                    let by = (random.below(100) as f64 - 50.0, random.below(9) as f64);
                    t.here.move_by(by.0, by.1);
                    moved = (moved.0 + by.0, moved.1 + by.1);
                }
            }
            t.run(random.below(40));
        }
        t.run(400);
        assert_eq!(t.at(), moved, "seed {seed}");
        let acts = t.take();
        assert_eq!(strokes(&acts), wanted, "seed {seed}");
        let mut still: BTreeSet<String> = down.iter().map(|c| (*c).to_owned()).collect();
        still.extend(buttons.iter().map(u8::to_string));
        assert_eq!(held(&acts), still, "seed {seed}");
        assert_eq!(t.there.take_missed(), 0);
        t.here.release_all(t.now);
        t.run(400);
        assert!(t.here.is_empty());
        assert_eq!(strokes(&t.take()).len(), still.len());
    }
}

#[test]
fn a_cut_lets_go_of_everything() {
    for seed in 0..20 {
        let mut t = Test::new(seed, 0.05, 5, 5);
        t.key("ShiftLeft");
        t.key("KeyA");
        t.here.press(0, t.now);
        t.here.set_fingers(true);
        t.run(700 + seed * 7);
        let repeats = |t: &Test| {
            let is_repeat = |a: &Act| {
                matches!(
                    a,
                    Act::KeyDown {
                        is_repeat: true,
                        ..
                    }
                )
            };
            let all = t.acts.iter().filter(|(_, a)| is_repeat(a));
            all.map(|(at, _)| *at).max()
        };
        assert!(repeats(&t).is_some());
        let cut = t.now;
        t.to.is_cut = true;
        t.back.is_cut = true;
        t.run(2000);
        let last = repeats(&t).unwrap();
        assert!(last <= cut + 250 + 10, "{}", last - cut);
        let (end, _) = *t.acts.last().unwrap();
        assert!(end <= cut + LEASE + 10, "{}", end - cut);
        assert!(t.here.is_lost());
        // Nothing that is pressed now is meant for later.
        assert!(!t.here.key_down("KeyB", 0, "b", "b", t.now));
        assert!(!t.here.text("b", t.now));
        let acts = t.take();
        assert!(held(&acts).is_empty());
        assert!(acts.contains(&Act::ScrollEnd));

        // It goes on, but what is still held isn't pressed again.
        t.to.is_cut = false;
        t.back.is_cut = false;
        t.run(1000);
        assert!(!t.here.is_lost());
        assert_eq!(strokes(&t.take()), Vec::<String>::new());
        t.here.key_up("KeyA", t.now);
        t.key("KeyB");
        t.run(300);
        assert_eq!(strokes(&t.take()), ["+KeyB"]);
    }
}

#[test]
fn what_was_held_up_is_not_done_later() {
    for seed in 0..20 {
        let mut t = Test::new(seed, 0.0, 5, 0);
        t.key("KeyA");
        t.run(100);
        t.to.is_frozen = true;
        for i in 0..100 {
            t.here.press(0, t.now);
            t.here.release(0, t.now);
            t.here.text(&i.to_string(), t.now);
            t.here.move_by(3.0, 0.0);
            if i == 10 {
                t.here.key_up("KeyA", t.now);
            }
            t.run(30);
        }
        t.to.is_frozen = false;
        t.run(1000);
        let acts = t.take();
        assert!(held(&acts).is_empty());
        assert_eq!(strokes(&acts), ["+KeyA", "-KeyA"], "seed {seed}");
        assert!(t.there.take_missed() > 0);
        // It works again.
        t.here.text("new", t.now);
        t.run(100);
        assert_eq!(strokes(&t.take()), ["“new”"]);
    }
}

#[test]
fn clicks_are_where_the_pointer_was() {
    for seed in 0..50 {
        let mut t = Test::new(seed, 0.5, 5, 30);
        t.here.move_by(812.5, 40.25);
        t.run(1);
        t.here.press(0, t.now);
        t.here.release(0, t.now);
        t.here.move_by(-700.0, 300.0);
        t.run(400);
        let press = t
            .acts
            .iter()
            .position(|(_, a)| *a == Act::Press(0))
            .unwrap();
        let after = t.acts.split_off(press);
        assert_eq!(t.at(), (812.5, 40.25), "seed {seed}");
        t.acts.extend(after);
        assert_eq!(t.at(), (112.5, 340.25), "seed {seed}");
    }
}

#[test]
fn sums_can_wrap_around() {
    let mut t = Test::new(1, 0.0, 1, 0);
    // Someone pushes against the edge of the screen for hours.
    for _ in 0..4000 {
        for _ in 0..20 {
            t.here.move_by(1e4, 0.0);
        }
        t.run(10);
    }
    t.run(50);
    assert_eq!(t.at().0, 4000.0 * 20.0 * 1e4);
}

#[test]
fn small_steps_add_up() {
    let mut t = Test::new(1, 0.0, 1, 0);
    for _ in 0..1000 {
        t.here.move_by(0.004, -0.001);
        t.here.scroll_by(0.0, f64::NAN);
    }
    t.run(50);
    let (x, y) = t.at();
    assert!((x - 4.0).abs() < 0.02 && (y + 1.0).abs() < 0.02, "{x} {y}");
}

#[test]
fn scrolling_has_a_start_and_an_end() {
    for seed in 0..20 {
        let mut t = Test::new(seed, 0.3, 5, 20);
        t.here.set_fingers(true);
        for _ in 0..40 {
            t.here.scroll_by(0.0, 4.0);
            t.run(16);
        }
        t.here.set_fingers(false);
        // It goes on by itself.
        t.here.scroll_by(0.0, 10.0);
        t.run(400);
        let acts = t.take();
        assert_eq!(acts.first(), Some(&Act::ScrollStart));
        let ends = acts.iter().filter(|a| **a == Act::ScrollEnd).count();
        assert_eq!(ends, 1);
        let all: f64 = acts
            .iter()
            .map(|a| if let Act::Scroll(_, y) = a { *y } else { 0.0 })
            .sum();
        assert_eq!(all, 170.0);
    }
}

#[test]
fn long_text_waits_for_its_place() {
    let mut t = Test::new(3, 0.0, 5, 0);
    t.here.text("a", t.now);
    assert!(t.here.long(1, t.now));
    t.here.text("c", t.now);
    t.run(100);
    assert_eq!(strokes(&t.take()), ["“a”"]);
    t.there.long(1, "b".repeat(1000));
    t.run(100);
    assert_eq!(
        strokes(&t.take()),
        [format!("“{}”", "b".repeat(1000)), "“c”".into()]
    );
    // One that never comes doesn't hold up the rest for ever.
    t.here.long(2, t.now);
    t.run(1100);
    t.here.text("d", t.now);
    t.run(100);
    assert_eq!(strokes(&t.take()), ["“d”"]);
    assert_eq!(t.there.take_missed(), 1);
}

#[test]
fn nobody_is_flooded() {
    let mut t = Test::new(3, 0.0, 1, 0);
    for _ in 0..500 {
        for _ in 0..10 {
            t.here.press(1, t.now);
            t.here.release(1, t.now);
        }
        t.run(1);
    }
    let presses = t.take().iter().filter(|a| **a == Act::Press(1)).count();
    assert!((100..=300).contains(&presses), "{presses}");
}

#[test]
fn nothing_is_said_without_a_reason() {
    let mut t = Test::new(3, 0.0, 5, 0);
    t.here.move_by(1.0, 0.0);
    t.run(200);
    assert_eq!((t.here.next(), t.there.next()), (None, None));
    assert_eq!(t.here.rtt().map(f64::round), Some(10.0));
    // While the pointer is over there, both hear from each other all the time.
    let mut t = Test::new(3, 0.0, 5, 0);
    t.here = Sender::new(5, true, t.now);
    t.run(3000);
    assert!(!t.here.is_lost() && t.there.heard().unwrap() + 110 > t.now);
    t.back.is_cut = true;
    t.run(900);
    assert!(t.here.is_lost());
}

#[test]
fn clocks_that_run_differently() {
    // An hour, in which the other clock falls back by a third of a second
    let (mut here, mut there) = (Sender::new(5, true, 0), Receiver::new(5, 0));
    for i in 0..36_000u64 {
        let now = i * 100;
        let theirs = now + now / 10_000;
        here.text("a", now);
        let data = here.poll(now, LARGE).unwrap();
        let mut acts = Vec::new();
        there.hear(&data, theirs, &mut acts);
        assert_eq!(acts, [Act::Text("a".into())], "after {now} ms");
        let echo = there.echo(theirs).unwrap();
        assert!(here.hear(&echo, now + 1));
    }
}

/// Anything can arrive, but what is held always ends.
#[test]
fn whatever_arrives() {
    let mut random = Random::new(9);
    for seed in 0..200 {
        let mut t = Test::new(seed, 0.0, 1, 0);
        let mut acts = Vec::new();
        for _ in 0..50 {
            t.key("KeyA");
            t.here.press(1, t.now);
            t.here.scroll_by(1.0, 1.0);
            t.now += 20;
            let Some(mut data) = t.here.poll(t.now, LARGE) else {
                continue;
            };
            for _ in 0..random.below(4) {
                // Not the version, or the session
                let at = 6 + random.below(90) as usize;
                data[at] = random.below(256) as u8;
            }
            t.there.hear(&data, t.now, &mut acts);
            t.there.echo(t.now);
            t.now += random.below(30);
        }
        t.there.tick(t.now + LEASE + 1, &mut acts);
        assert!(held(&acts).is_empty(), "seed {seed}");
        let known = |a: &Act| match a {
            Act::KeyDown { code, .. } => codes::number(code).is_some(),
            _ => true,
        };
        assert!(acts.iter().all(known));
    }
}
