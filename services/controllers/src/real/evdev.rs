//! Controllers as the kernel has them.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use byo_kit::watch::Watch;
use byo_pads::names::{Button, Lettering};
use byo_pads::state::State;
use tracing::{debug, info};

use super::database::{self, Mapping, Numbers};
use super::{Info, News, Tell};
use crate::input_event::{self as event, Axis, Bits, Raw};

const FOLDER: &str = "/dev/input";
/// What our own controllers say to be connected to, so we don't take them for real ones
pub const OURS: &str = "byo-controllers/";

const ABS_HAT: u16 = 0x10;
const ABS_COUNT: u16 = 0x40;
/// From here on, buttons are those of controllers, and before it of mice. Tablets follow.
const JOYSTICK: u16 = 0x120;
const GAMEPAD: u16 = 0x130;
const DIGITIZER: u16 = 0x140;
const DPAD: u16 = 0x220;
const HAPPY: u16 = 0x2c0;
const KEY_COUNT: u16 = 0x300;
const INPUT_PROP_ACCELEROMETER: u16 = 6;
const FF_RUMBLE: u16 = 0x50;

/// What the kernel's rules for controllers say
const BUTTONS: [(u16, Button); 19] = [
    (0x130, Button::South),
    (0x131, Button::East),
    (0x132, Button::C),
    (0x133, Button::North),
    (0x134, Button::West),
    (0x135, Button::Z),
    (0x136, Button::LeftTrigger),
    (0x137, Button::RightTrigger),
    (0x138, Button::LeftTrigger2),
    (0x139, Button::RightTrigger2),
    (0x13a, Button::Select),
    (0x13b, Button::Start),
    (0x13c, Button::Mode),
    (0x13d, Button::LeftThumb),
    (0x13e, Button::RightThumb),
    (0x220, Button::DPadUp),
    (0x221, Button::DPadDown),
    (0x222, Button::DPadLeft),
    (0x223, Button::DPadRight),
];

/// Joysticks, with the trigger first, then what the thumb reaches, and what is on the base
const STICK_BUTTONS: [(u16, Button); 10] = [
    (0x120, Button::RightTrigger2),
    (0x121, Button::South),
    (0x122, Button::East),
    (0x123, Button::West),
    (0x124, Button::North),
    (0x125, Button::RightTrigger),
    (0x126, Button::LeftTrigger),
    (0x127, Button::LeftTrigger2),
    (0x128, Button::Select),
    (0x129, Button::Start),
];

/// How often we try to open something
const MOST_TRIES: u8 = 5;
/// It isn't a controller.
const NEVER: u8 = u8::MAX;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Controller,
    Motion,
}

/// What a device has
struct Has {
    keys: Bits,
    axes: Vec<(u16, Axis)>,
    props: Bits,
}

impl Has {
    fn axis(&self, code: u16) -> Option<&Axis> {
        let mut all = self.axes.iter();
        all.find(|(c, _)| *c == code).map(|(_, axis)| axis)
    }

    fn kind(&self) -> Option<Kind> {
        if self.props.has(INPUT_PROP_ACCELEROMETER) {
            return Some(Kind::Motion);
        }
        let mut of_controllers = (JOYSTICK..DIGITIZER).chain(HAPPY..KEY_COUNT);
        let has_button = of_controllers.any(|b| self.keys.has(b));
        let has_stick = self.axis(event::ABS_X).is_some() || self.axis(ABS_HAT).is_some();
        // Keyboards and mice sometimes say that they have a few of these.
        let is_keyboard = (16..26).all(|k| self.keys.has(k));
        let is_mouse = self.keys.has(0x110) && self.keys.has(0x111);
        let has_cross = (DPAD..DPAD + 4).all(|b| self.keys.has(b));
        (has_button && (has_stick || has_cross) && !is_keyboard && !is_mouse)
            .then_some(Kind::Controller)
    }
}

/// How what it says becomes a state
enum Meaning {
    Listed(Mapping),
    /// As the kernel says. `is_swapped` is for a driver that calls the upper button the left one.
    Codes {
        is_swapped: bool,
    },
}

struct Reading {
    has: Has,
    meaning: Meaning,
    keys: Vec<(u16, bool)>,
    values: HashMap<u16, i32>,
}

impl Reading {
    /// SDL counts buttons from here on first, and then those before.
    fn order(keys: &Bits) -> Vec<(u16, bool)> {
        let all = (JOYSTICK..KEY_COUNT).chain(0x100..JOYSTICK);
        all.filter(|code| keys.has(*code))
            .map(|c| (c, false))
            .collect()
    }

    fn is_held(&self, code: u16) -> bool {
        self.keys.iter().any(|(c, is_held)| *c == code && *is_held)
    }

    /// From -1 to 1, downwards like the kernel
    fn axis(&self, code: u16) -> Option<f32> {
        let axis = self.has.axis(code)?;
        let value = self.values.get(&code).copied().unwrap_or(axis.value);
        Some(axis.part(value) * 2.0 - 1.0)
    }

    fn hat(&self, code: u16) -> i8 {
        self.axis(code).map_or(0, |v| match v {
            v if v < -0.3 => -1,
            v if v > 0.3 => 1,
            _ => 0,
        })
    }

    fn state(&self) -> State {
        match &self.meaning {
            Meaning::Listed(mapping) => {
                let is_hat = |code: u16| (ABS_HAT..ABS_HAT + 8).contains(&code);
                let axes = self.has.axes.iter().filter(|(code, _)| !is_hat(*code));
                let hats = (0..4)
                    .map(|n| ABS_HAT + n * 2)
                    .filter(|c| self.has.axis(*c).is_some());
                mapping.state(&Numbers {
                    buttons: self.keys.iter().map(|k| k.1).collect(),
                    axes: axes.filter_map(|(code, _)| self.axis(*code)).collect(),
                    hats: hats.map(|c| [self.hat(c), self.hat(c + 1)]).collect(),
                })
            }
            Meaning::Codes { is_swapped } => self.by_codes(*is_swapped),
        }
    }

    fn by_codes(&self, is_swapped: bool) -> State {
        let mut state = State::default();
        let is_joystick = !self.has.keys.has(GAMEPAD) && self.has.keys.has(JOYSTICK);
        let table: &[(u16, Button)] = if is_joystick {
            &STICK_BUTTONS
        } else {
            &BUTTONS
        };
        for (code, button) in table {
            let button = match button {
                Button::North if is_swapped => Button::West,
                Button::West if is_swapped => Button::North,
                other => *other,
            };
            if self.is_held(*code) {
                state.set(button, 1.0);
            }
        }
        let axis = |code| self.axis(code).unwrap_or(0.0);
        let hat = [self.hat(ABS_HAT), self.hat(ABS_HAT + 1)];
        if hat != [0, 0] {
            state.set_dpad([f32::from(hat[0]), -f32::from(hat[1])]);
        }
        state.left = [axis(event::ABS_X), -axis(event::ABS_Y)];
        let (z, rz) = (event::ABS_Z, event::ABS_RZ);
        if self.has.axis(event::ABS_RX).is_some() {
            state.right = [axis(event::ABS_RX), -axis(event::ABS_RY)];
            for (code, button) in [(z, Button::LeftTrigger2), (rz, Button::RightTrigger2)] {
                if let Some(value) = self.axis(code) {
                    state.set(button, ((value + 1.0) / 2.0).max(state.get(button)));
                }
            }
        } else if is_joystick {
            state.z[1] = axis(rz);
        } else {
            state.right = [axis(z), -axis(rz)];
        }
        // Gas and brake, or the lower triggers as the kernel's rules have them
        for (code, button) in [
            (0x0a, Button::LeftTrigger2),
            (0x09, Button::RightTrigger2),
            (0x15, Button::LeftTrigger2),
            (0x14, Button::RightTrigger2),
        ] {
            if let Some(axis) = self.has.axis(code) {
                let value = self.values.get(&code).copied().unwrap_or(axis.value);
                state.set(button, axis.part(value).max(state.get(button)));
            }
        }
        // A throttle that is all the way up is at the lower end.
        if let Some(throttle) = self.axis(0x06) {
            state.z[0] = -throttle;
        }
        if let Some(rudder) = self.axis(0x07) {
            state.z[1] = rudder;
        }
        state
    }

    fn buttons(&self) -> Vec<Button> {
        if let Meaning::Listed(mapping) = &self.meaning {
            return mapping.buttons();
        }
        let is_joystick = !self.has.keys.has(GAMEPAD) && self.has.keys.has(JOYSTICK);
        let table: &[(u16, Button)] = if is_joystick {
            &STICK_BUTTONS
        } else {
            &BUTTONS
        };
        let held = table.iter().filter(|(code, _)| self.has.keys.has(*code));
        let mut all: Vec<Button> = held.map(|(_, button)| *button).collect();
        if self.has.axis(ABS_HAT).is_some() {
            all.extend(Button::DPAD);
        }
        let has = |code| self.has.axis(code).is_some();
        if has(event::ABS_RX) && has(event::ABS_Z) || has(0x0a) || has(0x15) {
            all.extend([Button::LeftTrigger2, Button::RightTrigger2]);
        }
        all.sort();
        all.dedup();
        all
    }

    fn sticks(&self) -> usize {
        let has = |code| self.has.axis(code).is_some();
        match &self.meaning {
            Meaning::Listed(m) => {
                usize::from(m.has_left_stick()) + usize::from(m.has_right_stick())
            }
            Meaning::Codes { .. } => {
                let right = has(event::ABS_RX) || has(event::ABS_Z) && has(event::ABS_RZ);
                usize::from(has(event::ABS_X)) + usize::from(right)
            }
        }
    }

    fn hear(&mut self, raw: &Raw) {
        match raw.kind {
            event::EV_KEY => {
                let key = self.keys.iter_mut().find(|k| k.0 == raw.code);
                if let Some(key) = key {
                    key.1 = raw.value != 0;
                }
            }
            event::EV_ABS => {
                self.values.insert(raw.code, raw.value);
            }
            _ => {}
        }
    }
}

/// Something that can be told to a controller
pub struct Handle {
    file: Arc<File>,
    /// The number that the kernel has for our effect
    effect: Option<i16>,
}

impl Handle {
    /// Nobody else gets anything from it.
    pub fn grab(&self, is_ours: bool) -> bool {
        event::grab(self.file.as_raw_fd(), is_ours)
    }

    /// Both motors, from 0 to 1, for so many milliseconds. 0 ends it.
    pub fn rumble(&mut self, strong: f32, weak: f32, time: u16) {
        let level = |v: f32| (v.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let fd = self.file.as_raw_fd();
        let id = self.effect.unwrap_or(-1);
        let Some(id) = event::upload_rumble(fd, id, level(strong), level(weak), time) else {
            return;
        };
        self.effect = Some(id);
        let value = i32::from(time > 0 && strong + weak > 0.0);
        let play = Raw::new(event::EV_FF, id as u16, value);
        let _ = (&*self.file).write_all(&play.bytes());
    }
}

/// One that is open
struct Open {
    /// Controllers with sensors are several devices. This is the same for them.
    key: String,
    kind: Kind,
}

#[derive(Default)]
struct All {
    open: HashMap<PathBuf, Open>,
    /// Those that can't be read, which may change, as the rules for devices need a moment
    failed: HashMap<PathBuf, u8>,
    /// What motion sensors have said, for those with the same key
    motion: BTreeMap<String, Motion>,
}

#[derive(Clone, Copy, Default)]
struct Motion {
    gyro: [f32; 3],
    accelerometer: [f32; 3],
}

pub struct Devices {
    all: Arc<Mutex<All>>,
    tell: Tell,
    _watch: Option<Watch>,
}

impl Devices {
    pub fn new(tell: Tell) -> Self {
        let all = Arc::<Mutex<All>>::default();
        let (seen, told) = (all.clone(), tell.clone());
        let watch = Watch::new(move |_| look(&seen, &told));
        let watch = watch.map(|mut watch| {
            watch.folder(Path::new(FOLDER));
            watch
        });
        look(&all, &tell);
        Self {
            all,
            tell,
            _watch: watch,
        }
    }

    /// Try those again that couldn't be read. Whether there are any
    pub fn look_again(&self) -> bool {
        look(&self.all, &self.tell);
        let failed = &self.all.lock().unwrap().failed;
        failed.values().any(|tries| *tries < MOST_TRIES)
    }
}

fn look(all: &Arc<Mutex<All>>, tell: &Tell) {
    let Ok(folder) = fs::read_dir(FOLDER) else {
        return;
    };
    let is_event = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str());
        name.is_some_and(|n| n.starts_with("event"))
    };
    let paths: Vec<PathBuf> = { folder.flatten().map(|e| e.path()) }
        .filter(is_event)
        .collect();
    let failed = &mut all.lock().unwrap().failed;
    failed.retain(|path, _| paths.contains(path));
    for path in paths {
        let is_known = {
            let all = all.lock().unwrap();
            all.open.contains_key(&path) || all.failed.get(&path) == Some(&NEVER)
        };
        if is_known {
            continue;
        }
        // Without writing, there is no rumble.
        let open = |writes| {
            let mut options = OpenOptions::new();
            options
                .read(true)
                .write(writes)
                .custom_flags(libc::O_CLOEXEC);
            options.open(&path)
        };
        let file = match open(true).or_else(|_| open(false)) {
            Ok(file) => file,
            Err(error) => {
                // Those of keyboards and mice never can, which is right.
                debug!("can't open {}: {error}", path.display());
                let failed = &mut all.lock().unwrap().failed;
                let tries = failed.entry(path).or_default();
                *tries = (*tries + 1).min(MOST_TRIES);
                continue;
            }
        };
        all.lock().unwrap().failed.remove(&path);
        start(&path, file, all, tell);
    }
}

/// Where the kernel has more about a device
fn folder_of(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default();
    Path::new("/sys/class/input").join(name).join("device")
}

fn driver(path: &Path) -> String {
    let link = fs::read_link(folder_of(path).join("device/driver"));
    let name = link
        .ok()
        .and_then(|l| Some(l.file_name()?.to_str()?.to_owned()));
    name.unwrap_or_default()
}

/// How full its battery is, in percent
pub fn battery(path: &Path) -> Option<(u8, bool)> {
    let supplies = fs::read_dir(folder_of(path).join("device/power_supply")).ok()?;
    let supply = supplies.flatten().next()?.path();
    let read = |name: &str| fs::read_to_string(supply.join(name)).ok();
    let charge = read("capacity")?.trim().parse().ok()?;
    let is_charging = read("status").is_some_and(|s| matches!(s.trim(), "Charging" | "Full"));
    Some((charge, is_charging))
}

fn start(path: &Path, file: File, all: &Arc<Mutex<All>>, tell: &Tell) {
    let fd = file.as_raw_fd();
    let has = what_it_has(fd);
    let (name, place) = (event::name(fd), event::place(fd));
    let kind = has.kind().filter(|_| !place.starts_with(OURS));
    let Some(kind) = kind else {
        // It is never looked at again until it is gone.
        remember(path, file, all);
        return;
    };
    let id = event::id(fd);
    let serial = event::serial(fd);
    // Without a serial number, the port is the same for all parts of a device.
    let port = place
        .rsplit_once("/input")
        .map_or(&*place, |(port, _)| port);
    let key = match (serial.is_empty(), port.is_empty()) {
        (false, _) => serial,
        (true, false) => port.to_owned(),
        (true, true) => path.display().to_string(),
    };
    info!("{kind:?} {name:?} at {}", path.display());
    let open = Open {
        key: key.clone(),
        kind,
    };
    let (gone, path) = (path.to_owned(), path.to_owned());
    all.lock().unwrap().open.insert(path.clone(), open);
    let file = Arc::new(file);
    let (shared, tell) = (all.clone(), tell.clone());
    let reader = file.clone();
    match kind {
        Kind::Motion => {
            std::thread::spawn(move || {
                read_motion(&reader, &has, &key, &shared, &tell);
                close(&gone, &shared, &tell);
            });
        }
        Kind::Controller => {
            let guid = database::guid(id.bus, id.vendor, id.product, id.version);
            let lettering = Lettering::of(id.vendor, &name);
            let mapping = database::find(&guid);
            let meaning = match mapping {
                Some(mapping) => Meaning::Listed(mapping),
                None => Meaning::Codes {
                    is_swapped: driver(&path) == "xpad" || id.vendor == 0x045e,
                },
            };
            let reading = Reading {
                keys: Reading::order(&has.keys),
                has,
                meaning,
                values: HashMap::new(),
            };
            let info = Info {
                key: key.clone(),
                name: name.clone(),
                lettering,
                buttons: reading.buttons(),
                sticks: reading.sticks(),
                can_rumble: event::bits(fd, event::EV_FF).has(FF_RUMBLE),
                kind: format!("{:04x}-{:04x}", id.vendor, id.product),
                path: Some(path),
            };
            tell(News::Added(info, Some(Handle { file, effect: None })));
            std::thread::spawn(move || {
                read(&reader, reading, &key, &shared, &tell);
                close(&gone, &shared, &tell);
            });
        }
    }
}

/// Something that isn't a controller. Keep it in mind, so it isn't opened with every change.
fn remember(path: &Path, file: File, all: &Arc<Mutex<All>>) {
    drop(file);
    let failed = &mut all.lock().unwrap().failed;
    failed.insert(path.to_owned(), NEVER);
}

fn close(path: &Path, all: &Mutex<All>, tell: &Tell) {
    let Some(open) = all.lock().unwrap().open.remove(path) else {
        return;
    };
    match open.kind {
        Kind::Controller => tell(News::Removed(open.key)),
        Kind::Motion => drop(all.lock().unwrap().motion.remove(&open.key)),
    }
}

fn what_it_has(fd: RawFd) -> Has {
    let axes = event::bits(fd, event::EV_ABS);
    let axes = (0..ABS_COUNT).filter(|code| axes.has(*code));
    Has {
        keys: event::bits(fd, event::EV_KEY),
        axes: axes.map(|code| (code, event::axis(fd, code))).collect(),
        props: event::props(fd),
    }
}

/// Events until the device is gone. `done` is for each of them that is complete.
fn events(mut file: &File, mut hear: impl FnMut(&Raw), mut done: impl FnMut()) -> io::Result<()> {
    let mut buffer = [0_u8; Raw::SIZE * 64];
    loop {
        let count = match file.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        for raw in buffer[..count].as_chunks::<{ Raw::SIZE }>().0 {
            let raw = Raw::from_bytes(raw);
            if raw.kind == event::EV_SYN {
                done();
            } else {
                hear(&raw);
            }
        }
    }
}

fn read(file: &File, reading: Reading, key: &str, all: &Mutex<All>, tell: &Tell) {
    let reading = std::cell::RefCell::new(reading);
    let send = || {
        let mut state = reading.borrow().state();
        if let Some(motion) = all.lock().unwrap().motion.get(key) {
            state.gyro = Some(motion.gyro);
            state.accelerometer = Some(motion.accelerometer);
        }
        tell(News::Changed(key.to_owned(), Box::new(state)));
    };
    send();
    let _ = events(file, |raw| reading.borrow_mut().hear(raw), send);
}

/// Accelerometers have the first three axes, in units for a g, and gyroscopes the next, in units for a degree per second.
fn read_motion(file: &File, has: &Has, key: &str, all: &Mutex<All>, tell: &Tell) {
    let mut values = [0_i32; 6];
    for (code, axis) in has.axes.iter().filter(|(c, _)| *c < 6) {
        values[usize::from(*code)] = axis.value;
    }
    let values = std::cell::RefCell::new(values);
    let unit = |code: usize| {
        let axis = has.axis(code as u16);
        axis.map_or(1.0, |a| a.resolution.max(1) as f32)
    };
    let hear = |raw: &Raw| {
        if raw.kind == event::EV_ABS
            && let Some(value) = values.borrow_mut().get_mut(usize::from(raw.code))
        {
            *value = raw.value;
        }
    };
    let send = || {
        let values = values.borrow();
        let of = |code: usize| values[code] as f32 / unit(code);
        let motion = Motion {
            accelerometer: [of(0), of(1), of(2)],
            gyro: [of(3), of(4), of(5)],
        };
        all.lock().unwrap().motion.insert(key.to_owned(), motion);
        let (gyro, pull) = (motion.gyro, motion.accelerometer);
        tell(News::Moved(key.to_owned(), gyro, pull));
    };
    let _ = events(file, hear, send);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(min: i32, max: i32) -> Axis {
        Axis {
            value: (min + max) / 2,
            min,
            max,
            ..Axis::default()
        }
    }

    fn reading(keys: &[u16], axes: &[(u16, Axis)], meaning: Meaning) -> Reading {
        let keys = Bits::of(keys);
        Reading {
            keys: Reading::order(&keys),
            has: Has {
                keys,
                axes: axes.to_vec(),
                props: Bits::of(&[]),
            },
            meaning,
            values: HashMap::new(),
        }
    }

    const USUAL: [u16; 11] = [
        0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e,
    ];

    #[test]
    fn a_usual_one() {
        let side = (-32768, 32767);
        let (stick, trigger) = (axis(side.0, side.1), axis(0, 255));
        let axes = [
            (0, stick),
            (1, stick),
            (
                2,
                Axis {
                    value: 0,
                    ..trigger
                },
            ),
            (3, stick),
            (4, stick),
            (
                5,
                Axis {
                    value: 0,
                    ..trigger
                },
            ),
            (0x10, axis(-1, 1)),
            (0x11, axis(-1, 1)),
        ];
        let codes = Meaning::Codes { is_swapped: true };
        let mut pad = reading(&USUAL, &axes, codes);
        assert_eq!(pad.has.kind(), Some(Kind::Controller));
        assert_eq!((pad.sticks(), pad.buttons().len()), (2, 11 + 4 + 2));
        assert!(pad.state().is_at_rest());
        // That driver says north, and means X, which is the left one.
        pad.hear(&Raw::new(event::EV_KEY, 0x133, 1));
        pad.hear(&Raw::new(event::EV_ABS, 1, -32768));
        pad.hear(&Raw::new(event::EV_ABS, 5, 255));
        pad.hear(&Raw::new(event::EV_ABS, 0x10, -1));
        let state = pad.state();
        assert!(state.is_pressed(Button::West) && !state.is_pressed(Button::North));
        assert!((state.left[1] - 1.0).abs() < 1e-4);
        assert_eq!(state.get(Button::RightTrigger2), 1.0);
        assert_eq!(state.dpad(), [-1.0, 0.0]);
    }

    #[test]
    fn a_joystick_with_a_throttle() {
        let axes = [
            (0, axis(0, 1023)),
            (1, axis(0, 1023)),
            (5, axis(0, 255)),
            (6, axis(0, 255)),
        ];
        let codes = Meaning::Codes { is_swapped: false };
        let mut stick = reading(&[0x120, 0x121, 0x122, 0x123], &axes, codes);
        assert_eq!(stick.has.kind(), Some(Kind::Controller));
        stick.hear(&Raw::new(event::EV_KEY, 0x120, 1));
        stick.hear(&Raw::new(event::EV_ABS, 6, 0));
        stick.hear(&Raw::new(event::EV_ABS, 5, 255));
        let state = stick.state();
        assert!(state.is_pressed(Button::RightTrigger2));
        assert_eq!(state.z, [1.0, 1.0]);
    }

    #[test]
    fn what_isnt_one() {
        let codes = || Meaning::Codes { is_swapped: false };
        let keyboard: Vec<u16> = (1..120).chain([0x120]).collect();
        let axes = [(0, axis(0, 10))];
        assert_eq!(reading(&keyboard, &axes, codes()).has.kind(), None);
        let mouse = [0x110, 0x111, 0x120];
        assert_eq!(reading(&mouse, &axes, codes()).has.kind(), None);
        assert_eq!(reading(&[0x145, 0x14a], &axes, codes()).has.kind(), None);
    }
}
