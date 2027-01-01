//! Input devices as the kernel has them, without libinput and udev.
//!
//! This knows keyboards, mice, tablets of virtual machines, touchscreens and the most important things about touchpads: one
//! finger moves the pointer, two scroll, and a tap is a click.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

use bevy::log::{debug, info};
use bevy::math::Vec2;

use super::{Event, Lights, Source, button};
use crate::engine::Phase;
use crate::kms::hotplug::Device;
use crate::kms::session::Session;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_LED: u16 = 0x11;
const SYN_DROPPED: u16 = 3;

const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const REL_WHEEL_EXACT: u16 = 11;
const REL_HWHEEL_EXACT: u16 = 12;

const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_SLOT: u16 = 0x2f;
const ABS_MT_X: u16 = 0x35;
const ABS_MT_Y: u16 = 0x36;
const ABS_TRACKING: u16 = 0x39;

const BTN_MOUSE: u16 = 0x110;
const BTN_TASK: u16 = 0x117;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOUCH: u16 = 0x14a;
/// One touches what one sees.
const INPUT_PROP_DIRECT: usize = 1;

/// `EVIOC…`: how the kernel makes numbers for requests that read `size` bytes
const fn request(number: u32, size: usize) -> libc::c_ulong {
    (2 << 30 | (size as u32) << 16 | (b'E' as u32) << 8 | number) as libc::c_ulong
}

/// As in the kernel, where `time` has two longs
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Raw {
    time: [libc::c_long; 2],
    kind: u16,
    code: u16,
    value: i32,
}

/// `input_absinfo`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Axis {
    value: i32,
    min: i32,
    max: i32,
    fuzz: i32,
    flat: i32,
    /// Units for a millimeter
    resolution: i32,
}

impl Axis {
    /// From 0 to 1
    fn part(&self, value: i32) -> f32 {
        let length = (self.max - self.min).max(1) as f32;
        ((value - self.min) as f32 / length).clamp(0.0, 1.0)
    }
}

/// A set of numbers, one bit for each
struct Bits([u8; 96]);

impl Bits {
    fn read(fd: RawFd, number: u32) -> Self {
        let mut bits = Self([0; 96]);
        // SAFETY: It writes at most as many bytes as are said.
        unsafe { libc::ioctl(fd, request(number, bits.0.len()) as _, bits.0.as_mut_ptr()) };
        bits
    }

    fn has(&self, number: u16) -> bool {
        let number = usize::from(number);
        self.0[number / 8] >> (number % 8) & 1 == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Keyboard,
    Mouse,
    /// It knows where it is, such as the pointer of a virtual machine.
    Tablet,
    Touchscreen,
    Touchpad,
}

fn kind_of(keys: &Bits, relative: &Bits, absolute: &Bits, props: &Bits) -> Option<Kind> {
    let has_place = absolute.has(ABS_X) && absolute.has(ABS_Y) || absolute.has(ABS_MT_X);
    let is_direct = props.has(INPUT_PROP_DIRECT as u16);
    if has_place && keys.has(BTN_TOOL_FINGER) && !is_direct {
        Some(Kind::Touchpad)
    } else if has_place && !is_direct && keys.has(BTN_MOUSE) {
        // Those of QEMU can be touched, too.
        Some(Kind::Tablet)
    } else if has_place && (is_direct || keys.has(BTN_TOUCH)) {
        Some(Kind::Touchscreen)
    } else if relative.has(REL_X) && relative.has(REL_Y) {
        Some(Kind::Mouse)
    } else if (1..0x100).any(|k| keys.has(k)) {
        Some(Kind::Keyboard)
    } else {
        None
    }
}

/// A finger, where the device is at it
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Finger {
    is_down: bool,
    was_down: bool,
    at: Vec2,
    /// What is new since the last report
    is_new: bool,
}

/// What a device has said since its last report
#[derive(Debug)]
struct Reader {
    kind: Kind,
    /// The axes for x and y
    axes: [Axis; 2],
    moved: Vec2,
    wheel: Vec2,
    /// It says steps of the wheel in 120 parts, too, and then the whole ones don't count.
    has_exact_wheel: bool,
    place: [i32; 2],
    has_place: bool,
    /// One that only knows a single finger has no slots.
    has_slots: bool,
    slot: usize,
    fingers: [Finger; 10],
    buttons: Vec<Event>,
    /// Events were lost, so what comes until the next report is no use.
    is_lost: bool,
    pad: Pad,
}

/// What fingers on a touchpad are doing. Times are in microseconds.
#[derive(Debug, Default)]
struct Pad {
    count: usize,
    middle: Vec2,
    /// When the first one came, and how far they have gone since
    since: i64,
    way: f32,
    most: usize,
    is_scrolling: bool,
}

/// How long and how far a finger may be there for a tap, in microseconds and millimeters
const TAP: (i64, f32) = (200_000, 2.0);

/// How many logical pixels a millimeter on a touchpad is for the pointer
const PAD_SPEED: f32 = 9.0;
const SCROLL_SPEED: f32 = 5.0;

/// Mice move further if they are fast, so that one can be exact, and still get to the other side. `by` is what has come since
/// the last report.
fn accelerated(by: Vec2) -> Vec2 {
    let speed = by.length();
    // As it is up to 4 steps, and up to twice as far from 16 on
    let gain = 1.0 + ((speed - 4.0) / 12.0).clamp(0.0, 1.0);
    by * gain
}

impl Reader {
    fn new(kind: Kind, axes: [Axis; 2], has_exact_wheel: bool, has_slots: bool) -> Self {
        Self {
            kind,
            axes,
            moved: Vec2::ZERO,
            wheel: Vec2::ZERO,
            has_exact_wheel,
            place: [axes[0].value, axes[1].value],
            has_place: false,
            has_slots,
            slot: 0,
            fingers: [Finger::default(); 10],
            buttons: Vec::new(),
            is_lost: false,
            pad: Pad::default(),
        }
    }

    fn read(&mut self, event: Raw, out: &mut Vec<Event>) {
        let (code, value) = (event.code, event.value);
        match event.kind {
            EV_SYN if code == SYN_DROPPED => self.is_lost = true,
            EV_SYN if code == 0 => {
                let was_lost = std::mem::take(&mut self.is_lost);
                if was_lost {
                    // Nothing that was held may stay so forever.
                    self.fingers.iter_mut().for_each(|f| f.is_down = false);
                }
                #[allow(clippy::unnecessary_cast)] // They are shorter on old computers.
                let time = event.time[0] as i64 * 1_000_000 + event.time[1] as i64;
                self.report(time, out);
            }
            _ if self.is_lost => {}
            EV_KEY => self.key(code, value, out),
            EV_REL => {
                let value = value as f32;
                match code {
                    REL_X => self.moved.x += value,
                    REL_Y => self.moved.y += value,
                    // Up is positive there.
                    REL_WHEEL if !self.has_exact_wheel => self.wheel.y -= value,
                    REL_HWHEEL if !self.has_exact_wheel => self.wheel.x += value,
                    REL_WHEEL_EXACT => self.wheel.y -= value / 120.0,
                    REL_HWHEEL_EXACT => self.wheel.x += value / 120.0,
                    _ => {}
                }
            }
            EV_ABS => self.axis(code, value),
            _ => {}
        }
    }

    fn key(&mut self, code: u16, value: i32, out: &mut Vec<Event>) {
        let is_down = value != 0;
        match code {
            // The kernel repeats them, and so do we, but only some.
            0..0x100 | 0x160.. if value != 2 => out.push(Event::Key {
                number: code,
                is_down,
            }),
            BTN_MOUSE..=BTN_TASK => {
                if let Some(name) = button(code) {
                    self.buttons.push(Event::Button { name, is_down });
                }
            }
            BTN_TOUCH if !self.has_slots => self.fingers[0].is_down = is_down,
            _ => {}
        }
    }

    fn axis(&mut self, code: u16, value: i32) {
        let slot = self.slot;
        match code {
            ABS_X | ABS_Y if !self.has_slots => {
                let axis = usize::from(code);
                self.place[axis] = value;
                self.has_place = true;
                let at = self.at(self.place);
                self.fingers[0].at = at;
                self.fingers[0].is_new = true;
            }
            // More fingers than we have are left out.
            ABS_SLOT => self.slot = usize::try_from(value).unwrap_or(usize::MAX),
            ABS_TRACKING if slot < self.fingers.len() => self.fingers[slot].is_down = value >= 0,
            ABS_MT_X | ABS_MT_Y if slot < self.fingers.len() => {
                let axis = usize::from(code - ABS_MT_X);
                let place = self.unit(axis, value);
                self.fingers[slot].at[axis] = place;
                self.fingers[slot].is_new = true;
            }
            _ => {}
        }
    }

    /// Millimeters on a touchpad, and a part of the screen otherwise
    fn unit(&self, axis: usize, value: i32) -> f32 {
        let info = &self.axes[axis];
        match self.kind {
            Kind::Touchpad if info.resolution > 0 => value as f32 / info.resolution as f32,
            // Most are about as large as this.
            Kind::Touchpad => info.part(value) * [100.0, 60.0][axis],
            _ => info.part(value),
        }
    }

    fn at(&self, place: [i32; 2]) -> Vec2 {
        Vec2::new(self.unit(0, place[0]), self.unit(1, place[1]))
    }

    fn report(&mut self, time: i64, out: &mut Vec<Event>) {
        match self.kind {
            Kind::Touchscreen => self.touch(out),
            Kind::Touchpad => self.pad(time, out),
            Kind::Tablet if self.has_place => out.push(Event::Place(self.at(self.place))),
            _ => {}
        }
        self.has_place = false;
        let moved = std::mem::take(&mut self.moved);
        if moved != Vec2::ZERO {
            out.push(Event::Move(accelerated(moved)));
        }
        // After that, as they are for where it is now
        out.append(&mut self.buttons);
        let wheel = std::mem::take(&mut self.wheel);
        if wheel != Vec2::ZERO {
            out.push(Event::Wheel(wheel));
        }
    }

    fn touch(&mut self, out: &mut Vec<Event>) {
        for (number, finger) in self.fingers.iter_mut().enumerate() {
            let phase = match (finger.was_down, finger.is_down) {
                (false, true) => Phase::Start,
                (true, true) if finger.is_new => Phase::Move,
                (true, false) => Phase::End,
                _ => continue,
            };
            out.push(Event::Touch {
                finger: number as u64,
                phase,
                at: finger.is_down.then_some(finger.at),
            });
            finger.was_down = finger.is_down;
            finger.is_new = false;
        }
    }

    fn pad(&mut self, time: i64, out: &mut Vec<Event>) {
        let down = self.fingers.iter().filter(|f| f.is_down);
        let (count, sum) = down.fold((0, Vec2::ZERO), |(n, sum), f| (n + 1, sum + f.at));
        let middle = sum / count.max(1) as f32;
        let pad = &mut self.pad;
        // With another number of fingers, their middle is somewhere else.
        let by = match count == pad.count && count > 0 {
            true => middle - pad.middle,
            false => Vec2::ZERO,
        };
        if pad.count == 0 && count > 0 {
            (pad.since, pad.way, pad.most) = (time, 0.0, 0);
        }
        pad.way += by.length();
        pad.most = pad.most.max(count);
        if pad.is_scrolling && count != 2 {
            pad.is_scrolling = false;
            let (by, phase) = (Vec2::ZERO, Phase::End);
            out.push(Event::Scroll { by, phase });
        }
        if by != Vec2::ZERO {
            match count {
                1 => out.push(Event::Move(by * PAD_SPEED)),
                // What one sees follows the fingers.
                2 if pad.is_scrolling || pad.way > 1.0 => {
                    let phase = match pad.is_scrolling {
                        true => Phase::Move,
                        false => Phase::Start,
                    };
                    pad.is_scrolling = true;
                    let by = -by * SCROLL_SPEED;
                    out.push(Event::Scroll { by, phase });
                }
                _ => {}
            }
        }
        let is_tap = time - pad.since < TAP.0 && pad.way < TAP.1;
        if pad.count > 0 && count == 0 && is_tap {
            let name = match pad.most {
                1 => Some("left"),
                2 => Some("right"),
                3 => Some("middle"),
                _ => None,
            };
            for is_down in [true, false] {
                out.extend(name.map(|name| Event::Button { name, is_down }));
            }
        }
        (pad.count, pad.middle) = (count, middle);
    }

    /// What is down now won't be let go of by this device any more.
    fn end(&mut self, out: &mut Vec<Event>) {
        for (number, _) in self.fingers.iter().enumerate().filter(|(_, f)| f.was_down) {
            out.push(Event::Touch {
                finger: number as u64,
                phase: Phase::Cancel,
                at: None,
            });
        }
    }
}

struct Opened {
    file: Option<File>,
    reader: Reader,
    has_lights: bool,
}

pub struct Evdev {
    session: Session,
    devices: BTreeMap<PathBuf, Opened>,
    lights: Lights,
    /// What devices that are gone had to say
    left: Vec<Event>,
}

impl Evdev {
    pub fn new(session: Session) -> Self {
        let mut new = Self {
            session,
            devices: BTreeMap::new(),
            lights: Lights::default(),
            left: Vec::new(),
        };
        new.find();
        new
    }

    fn find(&mut self) {
        let all = std::fs::read_dir("/dev/input").into_iter().flatten();
        for entry in all.flatten() {
            if entry.file_name().to_string_lossy().starts_with("event") {
                self.add(&entry.path());
            }
        }
    }

    fn add(&mut self, path: &Path) {
        if self.devices.contains_key(path) {
            return;
        }
        let fd = match self.session.open(path) {
            Ok(fd) => fd,
            Err(e) => return debug!("{}: {e}", path.display()),
        };
        let raw = fd.as_raw_fd();
        let (relative, absolute) = (Bits::read(raw, 0x22), Bits::read(raw, 0x23));
        let kind = kind_of(
            &Bits::read(raw, 0x21),
            &relative,
            &absolute,
            &Bits::read(raw, 0x09),
        );
        let Some(kind) = kind else {
            return self.session.close(fd);
        };
        let has_slots = absolute.has(ABS_SLOT) && absolute.has(ABS_MT_X);
        let codes = match has_slots {
            true => [ABS_MT_X, ABS_MT_Y],
            false => [ABS_X, ABS_Y],
        };
        let axes = codes.map(|code| {
            let mut axis = Axis::default();
            let number = request(0x40 + u32::from(code), size_of::<Axis>());
            let _ = crate::kms::console::call(raw, number, &mut axis);
            axis
        });
        let mut name = [0_u8; 128];
        // SAFETY: It writes at most as many bytes as are said.
        unsafe { libc::ioctl(raw, request(0x06, name.len()) as _, name.as_mut_ptr()) };
        let name = String::from_utf8_lossy(&name);
        info!("input: {} ({kind:?})", name.trim_end_matches('\0'));
        let mut new = Opened {
            file: Some(fd.into()),
            reader: Reader::new(kind, axes, relative.has(REL_WHEEL_EXACT), has_slots),
            has_lights: Bits::read(raw, 0x20).has(EV_LED),
        };
        new.show_lights(self.lights);
        self.devices.insert(path.to_owned(), new);
    }

    fn remove(&mut self, path: &Path) {
        if let Some(mut device) = self.devices.remove(path) {
            device.reader.end(&mut self.left);
            if let Some(file) = device.file.take() {
                self.session.close(OwnedFd::from(file));
            }
        }
    }
}

impl Opened {
    fn show_lights(&mut self, lights: Lights) {
        let Some(file) = self.file.as_mut().filter(|_| self.has_lights) else {
            return;
        };
        let all = [lights.num, lights.caps];
        let mut bytes = Vec::new();
        for (code, is_on) in (0..).zip(all) {
            let event = Raw {
                kind: EV_LED,
                code,
                value: is_on.into(),
                ..Raw::default()
            };
            bytes.extend(bytes_of(&event));
        }
        bytes.extend(bytes_of(&Raw::default()));
        let _ = file.write_all(&bytes);
    }
}

const SIZE: usize = size_of::<Raw>();

fn bytes_of(event: &Raw) -> [u8; SIZE] {
    // SAFETY: It has only numbers, without space in between.
    unsafe { std::mem::transmute(*event) }
}

impl Source for Evdev {
    fn fds(&self) -> Vec<RawFd> {
        let files = self.devices.values().filter_map(|d| d.file.as_ref());
        files.map(AsRawFd::as_raw_fd).collect()
    }

    fn read(&mut self) -> Vec<Event> {
        let mut found = std::mem::take(&mut self.left);
        let mut gone = Vec::new();
        for (path, device) in &mut self.devices {
            let Some(file) = &mut device.file else {
                continue;
            };
            let mut bytes = [0; SIZE * 64];
            loop {
                match file.read(&mut bytes) {
                    Ok(count) if count > 0 => {
                        for event in bytes[..count].as_chunks::<SIZE>().0 {
                            // SAFETY: Any bytes are such a struct.
                            let event: Raw = unsafe { std::mem::transmute(*event) };
                            device.reader.read(event, &mut found);
                        }
                    }
                    Err(e) if e.raw_os_error() == Some(libc::ENODEV) => {
                        gone.push(path.clone());
                        break;
                    }
                    _ => break,
                }
            }
        }
        for path in gone {
            self.remove(&path);
            found.append(&mut self.left);
        }
        found
    }

    fn plugged(&mut self, device: &Device) {
        let path = Path::new("/dev").join(&device.name);
        let is_event = path
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"event"));
        match &*device.action {
            "add" | "change" if is_event => self.add(&path),
            "remove" => self.remove(&path),
            _ => {}
        }
    }

    fn show_lights(&mut self, lights: Lights) {
        self.lights = lights;
        (self.devices.values_mut()).for_each(|d| d.show_lights(lights));
    }

    fn leave(&mut self) {
        let all: Vec<_> = self.devices.keys().cloned().collect();
        all.iter().for_each(|path| self.remove(path));
        self.left.clear();
    }

    fn enter(&mut self) {
        self.find();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(numbers: &[u16]) -> Bits {
        let mut bits = Bits([0; 96]);
        for number in numbers {
            bits.0[usize::from(*number) / 8] |= 1 << (number % 8);
        }
        bits
    }

    #[test]
    fn kinds_of_devices() {
        let none = || bits(&[]);
        let kind = |keys: &[u16], relative: &[u16], absolute: &[u16], props: &[u16]| {
            kind_of(&bits(keys), &bits(relative), &bits(absolute), &bits(props))
        };
        assert_eq!(kind(&[30, 48], &[], &[], &[]), Some(Kind::Keyboard));
        assert_eq!(kind(&[BTN_MOUSE], &[0, 1, 8], &[], &[]), Some(Kind::Mouse));
        assert_eq!(kind(&[BTN_MOUSE], &[8], &[0, 1], &[]), Some(Kind::Tablet));
        assert_eq!(
            kind(&[BTN_TOUCH], &[], &[0, 1], &[]),
            Some(Kind::Touchscreen)
        );
        let both = [BTN_MOUSE, BTN_TOUCH];
        assert_eq!(kind(&both, &[8], &[0, 1], &[]), Some(Kind::Tablet));
        let pad = [BTN_MOUSE, BTN_TOUCH, BTN_TOOL_FINGER];
        assert_eq!(
            kind(&pad, &[], &[0, 1, 0x35, 0x36], &[0]),
            Some(Kind::Touchpad)
        );
        assert_eq!(
            kind(&pad, &[], &[0, 1, 0x35, 0x36], &[1]),
            Some(Kind::Touchscreen)
        );
        // A button for power is a keyboard, too, and a sensor is nothing.
        assert_eq!(kind(&[116], &[], &[], &[]), Some(Kind::Keyboard));
        assert_eq!(kind_of(&none(), &none(), &bits(&[2]), &none()), None);
    }

    fn run(reader: &mut Reader, events: &[(u16, u16, i32)], time: i64) -> Vec<Event> {
        let mut out = Vec::new();
        for (kind, code, value) in events {
            let event = Raw {
                time: [(time / 1_000_000) as _, (time % 1_000_000) as _],
                kind: *kind,
                code: *code,
                value: *value,
            };
            reader.read(event, &mut out);
        }
        out
    }

    fn axis(max: i32, resolution: i32) -> Axis {
        Axis {
            max,
            resolution,
            ..Axis::default()
        }
    }

    #[test]
    fn a_mouse() {
        let mut mouse = Reader::new(Kind::Mouse, [Axis::default(); 2], true, false);
        let events = [
            (EV_KEY, BTN_MOUSE, 1),
            (EV_REL, REL_X, 3),
            (EV_REL, REL_WHEEL, 1),
            (EV_REL, REL_WHEEL_EXACT, 120),
        ];
        assert_eq!(run(&mut mouse, &events, 0), [], "the report comes later");
        let found = run(&mut mouse, &[(EV_SYN, 0, 0)], 0);
        let wanted = [
            Event::Move(Vec2::new(3.0, 0.0)),
            Event::Button {
                name: "left",
                is_down: true,
            },
            Event::Wheel(Vec2::new(0.0, -1.0)),
        ];
        assert_eq!(found, wanted);
        // Fast ones go further, but never less far than slower ones.
        assert_eq!(accelerated(Vec2::new(2.0, 0.0)).x, 2.0);
        assert_eq!(accelerated(Vec2::new(0.0, -20.0)).y, -40.0);
        let all: Vec<_> = (0..40).map(|i| accelerated(Vec2::X * i as f32).x).collect();
        assert!(all.is_sorted());
    }

    #[test]
    fn fingers_on_a_screen() {
        let axes = [axis(1000, 0), axis(500, 0)];
        let mut screen = Reader::new(Kind::Touchscreen, axes, false, true);
        let down = [
            (EV_ABS, ABS_SLOT, 1),
            (EV_ABS, ABS_TRACKING, 77),
            (EV_ABS, ABS_MT_X, 500),
            (EV_ABS, ABS_MT_Y, 125),
            (EV_SYN, 0, 0),
        ];
        let touch = |phase, at: Option<(f32, f32)>| Event::Touch {
            finger: 1,
            phase,
            at: at.map(Vec2::from),
        };
        let found = run(&mut screen, &down, 0);
        assert_eq!(found, [touch(Phase::Start, Some((0.5, 0.25)))]);
        let found = run(&mut screen, &[(EV_ABS, ABS_MT_X, 1000), (EV_SYN, 0, 0)], 1);
        assert_eq!(found, [touch(Phase::Move, Some((1.0, 0.25)))]);
        assert_eq!(run(&mut screen, &[(EV_SYN, 0, 0)], 2), []);
        // More fingers than anyone has do nothing.
        let many = [
            (EV_ABS, ABS_SLOT, 40),
            (EV_ABS, ABS_MT_X, 7),
            (EV_SYN, 0, 0),
        ];
        assert_eq!(run(&mut screen, &many, 2), []);
        // The kernel had to leave some out.
        let lost = [
            (EV_SYN, SYN_DROPPED, 0),
            (EV_ABS, ABS_MT_X, 9),
            (EV_SYN, 0, 0),
        ];
        assert_eq!(run(&mut screen, &lost, 3), [touch(Phase::End, None)]);
    }

    #[test]
    fn a_touchpad() {
        let axes = [axis(1000, 10), axis(600, 10)];
        let mut pad = Reader::new(Kind::Touchpad, axes, false, true);
        let finger = |slot, x, y| {
            [
                (EV_ABS, ABS_SLOT, slot),
                (EV_ABS, ABS_TRACKING, slot),
                (EV_ABS, ABS_MT_X, x),
                (EV_ABS, ABS_MT_Y, y),
            ]
        };
        let end = [(EV_SYN, 0, 0)];
        let up = |slot| [(EV_ABS, ABS_SLOT, slot), (EV_ABS, ABS_TRACKING, -1)];
        // A tap
        let found = run(&mut pad, &[&finger(0, 500, 300)[..], &end].concat(), 0);
        assert_eq!(found, []);
        let found = run(&mut pad, &[&up(0)[..], &end].concat(), 100_000);
        let click = |name, is_down| Event::Button { name, is_down };
        assert_eq!(found, [click("left", true), click("left", false)]);
        // One finger moves the pointer, and is no tap then.
        run(
            &mut pad,
            &[&finger(0, 500, 300)[..], &end].concat(),
            1_000_000,
        );
        let found = run(
            &mut pad,
            &[&finger(0, 550, 300)[..], &end].concat(),
            1_050_000,
        );
        assert_eq!(found, [Event::Move(Vec2::new(5.0 * PAD_SPEED, 0.0))]);
        // A second one scrolls, without a jump when it comes.
        let found = run(
            &mut pad,
            &[&finger(1, 700, 300)[..], &end].concat(),
            1_060_000,
        );
        assert_eq!(found, []);
        let both = [&finger(0, 550, 320)[..], &finger(1, 700, 320), &end].concat();
        let found = run(&mut pad, &both, 1_070_000);
        let scroll = |y: f32, phase| Event::Scroll {
            by: Vec2::new(0.0, y),
            phase,
        };
        assert_eq!(found, [scroll(-2.0 * SCROLL_SPEED, Phase::Start)]);
        let found = run(&mut pad, &[&up(0)[..], &up(1), &end].concat(), 1_080_000);
        assert_eq!(found, [scroll(0.0, Phase::End)]);
        // Two fingers are the other button.
        let both = [&finger(0, 100, 100)[..], &finger(1, 300, 100), &end].concat();
        assert_eq!(run(&mut pad, &both, 2_000_000), []);
        let found = run(&mut pad, &[&up(0)[..], &up(1), &end].concat(), 2_100_000);
        assert_eq!(found, [click("right", true), click("right", false)]);
    }

    #[test]
    fn requests_of_the_kernel() {
        // EVIOCGABS(0), EVIOCGBIT(0, 96) and EVIOCGNAME(128)
        assert_eq!(request(0x40, size_of::<Axis>()), 0x8018_4540);
        assert_eq!(request(0x20, 96), 0x8060_4520);
        assert_eq!(request(0x06, 128), 0x8080_4506);
    }
}
