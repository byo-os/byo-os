//! Apps that don't know about us, such as games in Wayland, X11 and Wine: a controller that the kernel makes for us, or keys and a
//! mouse.

use byo_pads::names::Button;
use byo_pads::state::State;

#[cfg(target_os = "linux")]
pub use linux::{Made, is_read_by};

/// What the kernel's controllers have, and what is on ours
#[cfg(target_os = "linux")]
mod linux {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    use byo_pads::names::Button;
    use byo_pads::state::State;

    use crate::input_event::{self as event, Axis, Effect, Id, Raw, request};
    use crate::real::evdev::OURS;

    const PATH: &str = "/dev/uinput";
    /// Most games know this one best, and it has all that there is.
    const NAME: &str = "Microsoft X-Box 360 pad";
    const ID: Id = Id {
        bus: 3,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
    };
    /// As that driver has them, which calls the left one north
    const BUTTONS: [(Button, u16); 11] = [
        (Button::South, 0x130),
        (Button::East, 0x131),
        (Button::West, 0x133),
        (Button::North, 0x134),
        (Button::LeftTrigger, 0x136),
        (Button::RightTrigger, 0x137),
        (Button::Select, 0x13a),
        (Button::Start, 0x13b),
        (Button::Mode, 0x13c),
        (Button::LeftThumb, 0x13d),
        (Button::RightThumb, 0x13e),
    ];
    const STICK: i32 = 32767;
    const TRIGGER: i32 = 255;
    const AXES: [(u16, i32, i32); 8] = [
        (event::ABS_X, -STICK - 1, STICK),
        (event::ABS_Y, -STICK - 1, STICK),
        (event::ABS_Z, 0, TRIGGER),
        (event::ABS_RX, -STICK - 1, STICK),
        (event::ABS_RY, -STICK - 1, STICK),
        (event::ABS_RZ, 0, TRIGGER),
        (0x10, -1, 1),
        (0x11, -1, 1),
    ];
    const FF_RUMBLE: u16 = 0x50;
    const UI_FF_UPLOAD: u16 = 1;
    const UI_FF_ERASE: u16 = 2;
    const EFFECTS: u32 = 16;

    const fn order(direction: u32, number: u32, size: usize) -> libc::c_ulong {
        request(direction, b'U', number, size)
    }

    #[repr(C)]
    struct Setup {
        id: Id,
        name: [u8; 80],
        effects: u32,
    }

    #[repr(C)]
    struct AxisSetup {
        code: u16,
        axis: Axis,
    }

    /// `uinput_ff_upload`, and the same for its end, which only needs the first two
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Upload {
        id: u32,
        done: i32,
        effect: Effect,
        old: Effect,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Erase {
        id: u32,
        done: i32,
        effect: u32,
    }

    /// A controller that others see as if it were connected
    pub struct Made {
        file: File,
        /// Where others can open it
        path: Option<PathBuf>,
        last: Vec<(u16, u16, i32)>,
        effects: [(u16, u16); EFFECTS as usize],
    }

    impl Made {
        /// The system has to let us, which it only does if someone has added a rule for it (`70-byo-controllers.rules`).
        pub fn new(number: usize) -> io::Result<Self> {
            let mut options = OpenOptions::new();
            options.read(true).write(true);
            options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
            let file = options.open(PATH)?;
            let fd = file.as_raw_fd();
            let set = |number: u32, value: u16| {
                let order = order(1, number, size_of::<libc::c_int>());
                // SAFETY: It takes a number, not an address.
                match unsafe { libc::ioctl(fd, order as _, libc::c_int::from(value)) } {
                    0 => Ok(()),
                    _ => Err(io::Error::last_os_error()),
                }
            };
            for kind in [event::EV_KEY, event::EV_ABS, event::EV_FF] {
                set(100, kind)?;
            }
            BUTTONS.iter().try_for_each(|(_, code)| set(101, *code))?;
            set(107, FF_RUMBLE)?;
            let place = std::ffi::CString::new(format!("{OURS}{number}"))?;
            // SAFETY: It reads text that ends with 0.
            unsafe { libc::ioctl(fd, order(1, 108, size_of::<usize>()) as _, place.as_ptr()) };
            for (code, min, max) in AXES {
                set(103, code)?;
                let setup = AxisSetup {
                    code,
                    axis: Axis {
                        min,
                        max,
                        fuzz: if max == STICK { 16 } else { 0 },
                        flat: if max == STICK { 128 } else { 0 },
                        ..Axis::default()
                    },
                };
                // SAFETY: It reads as much as is said.
                unsafe {
                    libc::ioctl(
                        fd,
                        order(1, 4, size_of::<AxisSetup>()) as _,
                        &raw const setup,
                    )
                };
            }
            let mut name = [0; 80];
            name[..NAME.len()].copy_from_slice(NAME.as_bytes());
            let setup = Setup {
                id: ID,
                name,
                effects: EFFECTS,
            };
            // SAFETY: as above
            let done =
                unsafe { libc::ioctl(fd, order(1, 3, size_of::<Setup>()) as _, &raw const setup) };
            // SAFETY: It takes nothing.
            if done < 0 || unsafe { libc::ioctl(fd, order(0, 1, 0) as _) } < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                path: node(fd),
                file,
                last: Vec::new(),
                effects: [(0, 0); EFFECTS as usize],
            })
        }

        pub fn path(&self) -> Option<&Path> {
            self.path.as_deref()
        }

        pub fn hold(&mut self, state: &State) {
            let new = codes(state);
            let mut all = Vec::new();
            for (i, one) in new.iter().enumerate() {
                let old = self.last.get(i).map_or(0, |o| o.2);
                if old != one.2 {
                    all.extend(Raw::new(one.0, one.1, one.2).bytes());
                }
            }
            if all.is_empty() {
                return;
            }
            all.extend(Raw::new(event::EV_SYN, 0, 0).bytes());
            if self.file.write_all(&all).is_ok() {
                self.last = new;
            }
        }

        /// How strong a game wants both motors, if it has said so since the last time
        pub fn rumble(&mut self) -> Option<(f32, f32)> {
            let mut wanted = None;
            let mut raw = [0; Raw::SIZE];
            while matches!(self.file.read(&mut raw), Ok(Raw::SIZE)) {
                let raw = Raw::from_bytes(&raw);
                match (raw.kind, raw.code) {
                    (event::EV_UINPUT, UI_FF_UPLOAD) => self.upload(raw.value as u32),
                    (event::EV_UINPUT, UI_FF_ERASE) => self.erase(raw.value as u32),
                    (event::EV_FF, code) => {
                        let effect = self.effects.get(usize::from(code)).copied();
                        let level = |v: u16| f32::from(v) / f32::from(u16::MAX);
                        let on = effect.filter(|_| raw.value > 0);
                        wanted = Some(on.map_or((0.0, 0.0), |(s, w)| (level(s), level(w))));
                    }
                    _ => {}
                }
            }
            wanted
        }

        fn upload(&mut self, id: u32) {
            let mut upload = Upload {
                id,
                ..Upload::default()
            };
            let (fd, size) = (self.file.as_raw_fd(), size_of::<Upload>());
            // SAFETY: Both read and write as much as is said.
            if unsafe { libc::ioctl(fd, order(3, 200, size) as _, &raw mut upload) } < 0 {
                return;
            }
            let Effect {
                id, strong, weak, ..
            } = upload.effect;
            if let Some(effect) = usize::try_from(id)
                .ok()
                .and_then(|i| self.effects.get_mut(i))
            {
                *effect = (strong, weak);
            }
            upload.done = 0;
            // SAFETY: as above
            unsafe { libc::ioctl(fd, order(1, 201, size) as _, &raw const upload) };
        }

        fn erase(&mut self, id: u32) {
            let mut erase = Erase {
                id,
                ..Erase::default()
            };
            let (fd, size) = (self.file.as_raw_fd(), size_of::<Erase>());
            // SAFETY: as above
            unsafe {
                if libc::ioctl(fd, order(3, 202, size) as _, &raw mut erase) >= 0 {
                    libc::ioctl(fd, order(1, 203, size) as _, &raw const erase);
                }
            }
        }
    }

    /// Kinds, codes and values, always in the same order
    fn codes(state: &State) -> Vec<(u16, u16, i32)> {
        let buttons = BUTTONS
            .iter()
            .map(|(button, code)| (event::EV_KEY, *code, i32::from(state.is_pressed(*button))));
        let stick = |v: f32| (v.clamp(-1.0, 1.0) * STICK as f32) as i32;
        let trigger = |b| (state.get(b) * TRIGGER as f32) as i32;
        let [x, y] = state.dpad().map(|v| v.round() as i32);
        let values = [
            stick(state.left[0]),
            stick(-state.left[1]),
            trigger(Button::LeftTrigger2),
            stick(state.right[0]),
            stick(-state.right[1]),
            trigger(Button::RightTrigger2),
            x,
            -y,
        ];
        let axes = AXES.iter().zip(values);
        buttons
            .chain(axes.map(|((code, ..), v)| (event::EV_ABS, *code, v)))
            .collect()
    }

    /// Where the kernel has put it
    fn node(fd: std::os::fd::RawFd) -> Option<PathBuf> {
        let mut name = [0_u8; 64];
        let order = order(2, 44, name.len());
        // SAFETY: It writes at most as much as is said.
        let count = unsafe { libc::ioctl(fd, order as _, name.as_mut_ptr()) };
        let name = name.get(..usize::try_from(count).ok()?)?;
        let name = std::str::from_utf8(name.split(|b| *b == 0).next()?).ok()?;
        let folder = Path::new("/sys/devices/virtual/input").join(name);
        let mut all = fs::read_dir(folder).ok()?.flatten();
        let event = all.find(|e| e.file_name().to_string_lossy().starts_with("event"))?;
        Some(Path::new("/dev/input").join(event.file_name()))
    }

    /// Whether a program, or one that it has started, has one of these open
    pub fn is_read_by(pid: u32, paths: &[&Path]) -> bool {
        is_read_in(Path::new("/proc"), pid, paths)
    }

    fn is_read_in(proc: &Path, pid: u32, paths: &[&Path]) -> bool {
        let mut all = vec![pid];
        let mut seen = 0;
        while let Some(pid) = all.pop() {
            seen += 1;
            // Enough for a launcher, Wine and a game
            if seen > 200 {
                return false;
            }
            let folder = proc.join(pid.to_string());
            let files = fs::read_dir(folder.join("fd"))
                .into_iter()
                .flatten()
                .flatten();
            let mut links = files.filter_map(|f| fs::read_link(f.path()).ok());
            if links.any(|link| paths.contains(&&*link)) {
                return true;
            }
            for task in fs::read_dir(folder.join("task"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let children = fs::read_to_string(task.path().join("children"));
                let children = children.unwrap_or_default();
                all.extend(
                    children
                        .split_whitespace()
                        .filter_map(|c| c.parse::<u32>().ok()),
                );
            }
        }
        false
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sizes_are_those_of_the_kernel() {
            assert_eq!(size_of::<Setup>(), 92);
            assert_eq!(size_of::<AxisSetup>(), 28);
            #[cfg(target_pointer_width = "64")]
            assert_eq!((size_of::<Upload>(), size_of::<Erase>()), (104, 12));
        }

        #[test]
        fn what_the_kernel_is_told() {
            let mut state = State::default();
            state.set(Button::West, 1.0);
            state.set(Button::DPadUp, 1.0);
            state.left = [0.0, 1.0];
            let all = codes(&state);
            assert!(all.contains(&(event::EV_KEY, 0x133, 1)));
            assert!(all.contains(&(event::EV_ABS, 0x11, -1)));
            assert!(all.contains(&(event::EV_ABS, 1, -STICK)));
        }

        #[test]
        fn who_reads_it() {
            let proc = std::env::temp_dir().join(format!("byo-proc-{}", std::process::id()));
            for (pid, children) in [("7", "8 9"), ("9", "")] {
                let folder = proc.join(pid);
                fs::create_dir_all(folder.join("fd")).unwrap();
                fs::create_dir_all(folder.join("task").join(pid)).unwrap();
                fs::write(folder.join("task").join(pid).join("children"), children).unwrap();
            }
            let pad = Path::new("/dev/input/event77");
            std::os::unix::fs::symlink(pad, proc.join("9/fd/5")).unwrap();
            let is_read = is_read_in(&proc, 7, &[pad]);
            let others = is_read_in(&proc, 7, &[Path::new("/dev/input/event7")]);
            fs::remove_dir_all(&proc).unwrap();
            assert!(is_read && !others);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct Made;

#[cfg(not(target_os = "linux"))]
impl Made {
    pub fn new(_: usize) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub fn path(&self) -> Option<&std::path::Path> {
        None
    }

    pub fn hold(&mut self, _: &State) {}

    pub fn rumble(&mut self) -> Option<(f32, f32)> {
        None
    }
}

#[cfg(not(target_os = "linux"))]
pub fn is_read_by(_: u32, _: &[&std::path::Path]) -> bool {
    false
}

/// Keys that most games of a computer know, by what a controller has there
const KEYS: [(Button, &str, &str); 14] = [
    (Button::South, " ", "Space"),
    (Button::East, "Control", "ControlLeft"),
    (Button::West, "r", "KeyR"),
    (Button::North, "e", "KeyE"),
    (Button::LeftTrigger, "q", "KeyQ"),
    (Button::RightTrigger, "f", "KeyF"),
    (Button::LeftThumb, "Shift", "ShiftLeft"),
    (Button::RightThumb, "c", "KeyC"),
    (Button::Select, "Tab", "Tab"),
    (Button::Start, "Escape", "Escape"),
    (Button::DPadUp, "ArrowUp", "ArrowUp"),
    (Button::DPadDown, "ArrowDown", "ArrowDown"),
    (Button::DPadLeft, "ArrowLeft", "ArrowLeft"),
    (Button::DPadRight, "ArrowRight", "ArrowRight"),
];
const WALK: [(&str, &str); 4] = [("w", "KeyW"), ("s", "KeyS"), ("a", "KeyA"), ("d", "KeyD")];
/// Pixels per second
const LOOKS: f32 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Key(&'static str, &'static str),
    Mouse(&'static str),
}

/// What is held as keys and buttons of a mouse
pub fn as_keys(state: &State) -> Vec<Press> {
    let keys = KEYS.iter().filter(|(button, ..)| state.is_pressed(*button));
    let mut all: Vec<Press> = keys.map(|(_, key, code)| Press::Key(key, code)).collect();
    let [x, y] = state.left;
    for ((key, code), far) in WALK.into_iter().zip([y, -y, -x, x]) {
        if far > 0.4 {
            all.push(Press::Key(key, code));
        }
    }
    for (button, name) in [
        (Button::RightTrigger2, "left"),
        (Button::LeftTrigger2, "right"),
    ] {
        if state.is_pressed(button) {
            all.push(Press::Mouse(name));
        }
    }
    all
}

/// How far the mouse is moved in so many seconds
pub fn looks(state: &State, time: f32) -> (f32, f32) {
    let [x, y] = state.right;
    let far = x.hypot(y) * LOOKS * time;
    (x * far, -y * far)
}
