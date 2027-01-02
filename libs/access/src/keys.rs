//! Keys for those who can't press several at once, or press some by accident.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mod {
    Shift,
    Ctrl,
    Alt,
    Meta,
}

impl Mod {
    pub const ALL: [Self; 4] = [Self::Shift, Self::Ctrl, Self::Alt, Self::Meta];

    /// By the code of a key. AltGr is for characters, but can stick, too: it isn't here.
    pub fn of(code: &str) -> Option<Self> {
        Some(match code {
            "ShiftLeft" | "ShiftRight" => Self::Shift,
            "ControlLeft" | "ControlRight" => Self::Ctrl,
            "AltLeft" | "AltRight" => Self::Alt,
            "MetaLeft" | "MetaRight" | "SuperLeft" | "SuperRight" => Self::Meta,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Ctrl => "ctrl",
            Self::Alt => "alt",
            Self::Meta => "meta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stuck {
    /// For the next key
    Once,
    /// Until it is pressed again
    Locked,
}

/// Sticky Keys: a modifier that was pressed alone counts for the next key, and pressed twice for all of them.
#[derive(Debug, Default)]
pub struct Sticky {
    stuck: HashMap<Mod, Stuck>,
    held: HashSet<Mod>,
    /// Another key was pressed since the first of those that are held.
    is_used: bool,
}

impl Sticky {
    pub fn has(&self, m: Mod) -> bool {
        self.stuck.contains_key(&m)
    }

    /// For showing it, in the same order each time
    pub fn all(&self) -> Vec<(Mod, Stuck)> {
        let of = |m: Mod| self.stuck.get(&m).map(|s| (m, *s));
        Mod::ALL.into_iter().filter_map(of).collect()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A modifier is pressed or released.
    pub fn modifier(&mut self, m: Mod, down: bool) {
        if down {
            if self.held.is_empty() {
                self.is_used = false;
            }
            self.held.insert(m);
            return;
        }
        if !self.held.remove(&m) || self.is_used {
            return;
        }
        match self.stuck.get(&m) {
            None => self.stuck.insert(m, Stuck::Once),
            Some(Stuck::Once) => self.stuck.insert(m, Stuck::Locked),
            Some(Stuck::Locked) => self.stuck.remove(&m),
        };
    }

    /// Something else was pressed with them, such as a key or a button of the mouse. Call it once that is over, so that it is
    /// released with the same modifiers.
    pub fn used(&mut self) {
        self.is_used = true;
        self.stuck.retain(|_, stuck| *stuck == Stuck::Locked);
    }

    /// The same for what is pressed while they are held: that isn't for sticking.
    pub fn pressed(&mut self) {
        self.is_used = true;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timing {
    /// Slow Keys: how long a key has to be held
    pub slow: Duration,
    /// Bounce Keys: how long the same key does nothing after it was released
    pub bounce: Duration,
    /// How long a key has to be held before it repeats, if that is longer than the system says
    pub repeat: Duration,
    pub no_repeat: bool,
}

impl Timing {
    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}

/// Decides which presses count. `T` is whatever a key event is.
#[derive(Debug)]
pub struct Filter<T> {
    /// Held, but not long enough yet
    waiting: HashMap<String, (T, Instant)>,
    accepted: HashMap<String, Instant>,
    released: HashMap<String, Instant>,
}

impl<T> Default for Filter<T> {
    fn default() -> Self {
        Self {
            waiting: HashMap::new(),
            accepted: HashMap::new(),
            released: HashMap::new(),
        }
    }
}

impl<T> Filter<T> {
    /// A key is down. Returns it if it counts now.
    pub fn press(
        &mut self,
        code: &str,
        repeats: bool,
        key: T,
        timing: &Timing,
        now: Instant,
    ) -> Option<T> {
        if repeats {
            let since = *self.accepted.get(code)?;
            let is_long = now.saturating_duration_since(since) >= timing.repeat;
            return (is_long && !timing.no_repeat).then_some(key);
        }
        let released = self.released.get(code);
        if released.is_some_and(|at| now.saturating_duration_since(*at) < timing.bounce) {
            return None;
        }
        if !timing.slow.is_zero() {
            self.waiting
                .insert(code.to_owned(), (key, now + timing.slow));
            return None;
        }
        self.accepted.insert(code.to_owned(), now);
        Some(key)
    }

    /// A key is up. Returns it if it was down for others.
    pub fn release(&mut self, code: &str, key: T, now: Instant) -> Option<T> {
        self.waiting.remove(code);
        // One that was down before there was a filter is released, too.
        let was_down = self.accepted.remove(code).is_some();
        if was_down {
            self.released.insert(code.to_owned(), now);
        }
        was_down.then_some(key)
    }

    /// Those that were down when this began
    pub fn assume(&mut self, code: &str, now: Instant) {
        self.accepted.insert(code.to_owned(), now);
    }

    /// Those that have been held long enough by now, the first ones first
    pub fn ready(&mut self, now: Instant) -> Vec<T> {
        let due = self.waiting.iter().filter(|(_, (_, at))| *at <= now);
        let mut due: Vec<(Instant, String)> =
            due.map(|(code, (_, at))| (*at, code.clone())).collect();
        due.sort();
        let mut all = Vec::new();
        for (_, code) in due {
            if let Some((key, _)) = self.waiting.remove(&code) {
                self.accepted.insert(code, now);
                all.push(key);
            }
        }
        all
    }

    pub fn next(&self) -> Option<Instant> {
        self.waiting.values().map(|(_, at)| *at).min()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What a key of a U.S. keyboard types with Shift, for when nobody has pressed that. Letters of all languages are simply large.
pub fn with_shift(text: &str) -> String {
    const FROM: &str = "`1234567890-=[]\\;',./";
    const TO: &str = "~!@#$%^&*()_+{}|:\"<>?";
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && let Some(i) = FROM.find(c)
    {
        return TO[i..=i].to_owned();
    }
    text.to_uppercase()
}

/// What a key of the number pad does with the pointer
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mouse {
    /// The direction
    Move(f64, f64),
    Click,
    DoubleClick,
    /// Press and hold, and let go of it
    Hold,
    Drop,
    /// Which button the next clicks are with
    Use(&'static str),
}

pub fn mouse_key(code: &str) -> Option<Mouse> {
    Some(match code {
        "Numpad1" => Mouse::Move(-1.0, 1.0),
        "Numpad2" => Mouse::Move(0.0, 1.0),
        "Numpad3" => Mouse::Move(1.0, 1.0),
        "Numpad4" => Mouse::Move(-1.0, 0.0),
        "Numpad6" => Mouse::Move(1.0, 0.0),
        "Numpad7" => Mouse::Move(-1.0, -1.0),
        "Numpad8" => Mouse::Move(0.0, -1.0),
        "Numpad9" => Mouse::Move(1.0, -1.0),
        "Numpad5" => Mouse::Click,
        "NumpadAdd" => Mouse::DoubleClick,
        "Numpad0" => Mouse::Hold,
        "NumpadDecimal" => Mouse::Drop,
        "NumpadDivide" => Mouse::Use("left"),
        "NumpadMultiply" => Mouse::Use("middle"),
        "NumpadSubtract" => Mouse::Use("right"),
        _ => return None,
    })
}

/// How fast the pointer is after a key was held for so long, in pixels per second. It begins slowly, to get to small things.
pub fn mouse_speed(held: Duration, most: f64) -> f64 {
    let part = (held.as_secs_f64() / 1.2).min(1.0);
    40.0 + (most - 40.0).max(0.0) * part * part
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(sticky: &mut Sticky, m: Mod) {
        sticky.modifier(m, true);
        sticky.modifier(m, false);
    }

    #[test]
    fn modifiers_stick() {
        let mut keys = Sticky::default();
        tap(&mut keys, Mod::Ctrl);
        tap(&mut keys, Mod::Shift);
        assert_eq!(
            keys.all(),
            [(Mod::Shift, Stuck::Once), (Mod::Ctrl, Stuck::Once)]
        );
        keys.used();
        assert!(keys.all().is_empty());
        tap(&mut keys, Mod::Alt);
        tap(&mut keys, Mod::Alt);
        keys.used();
        assert_eq!(keys.all(), [(Mod::Alt, Stuck::Locked)]);
        tap(&mut keys, Mod::Alt);
        assert!(keys.all().is_empty());
    }

    /// Whoever can hold it while they press something doesn't want it to stick.
    #[test]
    fn usual_shortcuts_dont_stick() {
        let mut keys = Sticky::default();
        keys.modifier(Mod::Ctrl, true);
        keys.pressed();
        keys.modifier(Mod::Ctrl, false);
        assert!(!keys.has(Mod::Ctrl));
    }

    #[test]
    fn slow_keys() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let timing = Timing {
            slow: Duration::from_millis(300),
            ..Timing::default()
        };
        let mut keys = Filter::default();
        assert_eq!(keys.press("KeyA", false, 'a', &timing, at(0)), None);
        assert_eq!(keys.release("KeyA", 'a', at(200)), None);
        assert!(keys.ready(at(400)).is_empty());
        assert_eq!(keys.press("KeyB", false, 'b', &timing, at(500)), None);
        assert_eq!(keys.press("KeyB", true, 'b', &timing, at(700)), None);
        assert_eq!(keys.next(), Some(at(800)));
        assert_eq!(keys.ready(at(800)), ['b']);
        assert_eq!(keys.press("KeyB", true, 'b', &timing, at(900)), Some('b'));
        assert_eq!(keys.release("KeyB", 'b', at(950)), Some('b'));
    }

    #[test]
    fn bounces_and_repeats() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let timing = Timing {
            bounce: Duration::from_millis(500),
            repeat: Duration::from_millis(1000),
            ..Timing::default()
        };
        let mut keys = Filter::default();
        assert_eq!(keys.press("KeyA", false, 'a', &timing, at(0)), Some('a'));
        assert_eq!(keys.press("KeyA", true, 'a', &timing, at(600)), None);
        assert_eq!(keys.press("KeyA", true, 'a', &timing, at(1100)), Some('a'));
        assert!(keys.release("KeyA", 'a', at(1200)).is_some());
        assert_eq!(keys.press("KeyA", false, 'a', &timing, at(1400)), None);
        // Another key is fine, and so is the release of one that didn't count.
        assert_eq!(keys.press("KeyB", false, 'b', &timing, at(1400)), Some('b'));
        assert_eq!(keys.release("KeyA", 'a', at(1450)), None);
        assert_eq!(keys.press("KeyA", false, 'a', &timing, at(1800)), Some('a'));
    }

    #[test]
    fn shift() {
        assert_eq!(with_shift("a"), "A");
        assert_eq!(with_shift("ö"), "Ö");
        assert_eq!(with_shift("1"), "!");
        assert_eq!(with_shift("/"), "?");
        assert!(mouse_speed(Duration::ZERO, 1000.0) < 50.0);
        assert!(mouse_speed(Duration::from_secs(3), 1000.0) > 999.0);
    }
}
