//! Which QEMU there is, what it can do, and how it is started for a machine.
//!
//! What is in the file of a machine may come from someone else. So paths and names are either in JSON, or have their
//! commas doubled, and nothing of a machine is ever an option by itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use byo_kit::tr;
use byo_kit::{component, programs};
use serde_json::json;

use crate::disk;
use crate::machine::{Arch, FIRMWARE, Machine, System};
use crate::system::{self, Speed};

/// The name that the shared folder has in the machine
pub const SHARE: &str = "shared";

/// Sockets of a machine, in its folder for those
pub const CONTROL: &str = "qmp";
pub const SCREEN: &str = "vnc";
pub const LOG: &str = "log";

/// More processors than that need a newer kind of interrupt controller on ARM.
const OLD_GIC: u32 = 8;

/// `qemu-system-x86_64` or another one, and what is in it
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    pub path: PathBuf,
    devices: Vec<String>,
    sound: Vec<String>,
    /// Whether text can be copied from one to the other
    pub has_agent: bool,
    has_sandbox: bool,
    pub speed: Speed,
    /// The code of the UEFI firmware, and what it starts to remember with
    pub firmware: Option<(PathBuf, PathBuf)>,
}

/// All that there is
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub x86: Option<Program>,
    pub arm: Option<Program>,
    /// `qemu-img`
    pub tool: Option<PathBuf>,
}

impl Found {
    /// This starts programs, so it takes a moment.
    pub fn look() -> Self {
        let program = |arch: Arch| {
            let path = component::program(&format!("qemu-system-{}", arch.name()))?;
            Program::look(path, arch)
        };
        Self {
            x86: program(Arch::X86),
            arm: program(Arch::Arm),
            tool: component::program("qemu-img"),
        }
    }

    pub fn program(&self, arch: Arch) -> Option<&Program> {
        match arch {
            Arch::X86 => self.x86.as_ref(),
            Arch::Arm => self.arm.as_ref(),
        }
    }

    /// That of this computer first, as it is fast
    pub fn archs(&self) -> Vec<Arch> {
        let mut all: Vec<_> = Arch::ALL.into();
        all.retain(|a| self.program(*a).is_some());
        all.sort_by_key(|a| Some(*a) != Arch::of_host());
        all
    }
}

impl Program {
    fn look(path: PathBuf, arch: Arch) -> Option<Self> {
        let ask = |words: &[&str]| {
            let mut command = Command::new(&path);
            let done = programs::run(command.args(words), Duration::from_secs(20));
            done.map_or(String::new(), |d| d.text())
        };
        let version = version(&ask(&["--version"]))?;
        tracing::debug!("{} is QEMU {version}", path.display());
        Some(Self {
            speed: speed(system::speed(arch), &lines(&ask(&["-accel", "help"]))),
            devices: devices(&ask(&["-device", "help"])),
            sound: lines(&ask(&["-audiodev", "help"])),
            has_agent: lines(&ask(&["-chardev", "help"])).contains(&"qemu-vdagent".into()),
            has_sandbox: ask(&["--help"]).contains("\n-sandbox "),
            firmware: firmware(&path, arch),
            path,
        })
    }

    fn has(&self, device: &str) -> bool {
        self.devices.iter().any(|d| d == device)
    }

    /// What plays sound, if there is something
    fn sound(&self) -> Option<&'static str> {
        let has = |name: &&&str| self.sound.iter().any(|s| s == **name);
        let mut all = system::SOUND.iter().filter(has);
        all.find(|name| system::has_sound(name)).copied()
    }
}

/// How fast machines are. The system may have something that this QEMU can't use.
fn speed(here: Speed, accelerators: &[String]) -> Speed {
    match here {
        Speed::Fast(name) if !accelerators.iter().any(|a| a == name) => Speed::Slow(tr!(
            "This version of QEMU doesn’t support hardware virtualization."
        )),
        speed => speed,
    }
}

/// `8.2.2` from `QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1)`
fn version(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("version ")?;
    let version = rest.split([' ', '\n', '(']).next()?;
    let is_version = version.starts_with(|c: char| c.is_ascii_digit());
    is_version.then(|| byo_kit::page::cut(version, 20))
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim().to_owned()).collect()
}

/// `VGA` from `name "VGA", bus PCI`
fn devices(text: &str) -> Vec<String> {
    let name = |line: &str| {
        let (name, _) = line.strip_prefix("name \"")?.split_once('"')?;
        Some(name.to_owned())
    };
    text.lines().filter_map(name).collect()
}

/// Where the firmware is depends on who has packaged it.
fn firmware(program: &Path, arch: Arch) -> Option<(PathBuf, PathBuf)> {
    let next_to = |path: &Path| Some(path.parent()?.parent()?.join("share/qemu"));
    let real = program.canonicalize().ok();
    let mut own: Vec<_> = next_to(program).into_iter().collect();
    own.extend(real.as_deref().and_then(next_to));
    own.push("/usr/share/qemu".into());
    let (names, others): (_, &[_]) = match arch {
        Arch::X86 => (
            ["edk2-x86_64-code.fd", "edk2-i386-vars.fd"],
            &[
                ["OVMF/OVMF_CODE_4M.fd", "OVMF/OVMF_VARS_4M.fd"],
                ["edk2/x64/OVMF_CODE.4m.fd", "edk2/x64/OVMF_VARS.4m.fd"],
                ["edk2/ovmf/OVMF_CODE.fd", "edk2/ovmf/OVMF_VARS.fd"],
                ["qemu/ovmf-x86_64-code.bin", "qemu/ovmf-x86_64-vars.bin"],
                ["OVMF/OVMF_CODE.fd", "OVMF/OVMF_VARS.fd"],
            ],
        ),
        Arch::Arm => (
            ["edk2-aarch64-code.fd", "edk2-arm-vars.fd"],
            &[
                ["AAVMF/AAVMF_CODE.no-secboot.fd", "AAVMF/AAVMF_VARS.fd"],
                ["AAVMF/AAVMF_CODE.fd", "AAVMF/AAVMF_VARS.fd"],
                ["edk2/aarch64/QEMU_CODE.fd", "edk2/aarch64/QEMU_VARS.fd"],
                [
                    "edk2/aarch64/QEMU_EFI-pflash.raw",
                    "edk2/aarch64/vars-template-pflash.raw",
                ],
                ["qemu/aavmf-aarch64-code.bin", "qemu/aavmf-aarch64-vars.bin"],
            ],
        ),
    };
    let own = own.iter().map(|folder| names.map(|n| folder.join(n)));
    let share = Path::new("/usr/share");
    let others = others.iter().map(|names| names.map(|n| share.join(n)));
    own.chain(others)
        .find(|both| both.iter().all(|p| p.is_file()))
        .map(|[code, memory]| (code, memory))
}

/// In options such as `a=b,c=d`, a comma in a value is written twice.
fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

/// QEMU only takes text. It has to be a whole path, as others could mean something else, such as `nbd:…`.
fn path(path: &Path) -> Result<&str, String> {
    let text = path.to_str().filter(|_| path.is_absolute());
    let text = text.filter(|t| !t.contains(['\0', '\n']));
    text.ok_or_else(|| {
        tr!(
            "“{path}” can’t be used, because of its name.",
            path = path.display()
        )
    })
}

/// What to start QEMU with. `sockets` is a folder that nobody else may look into.
pub fn arguments(
    machine: &Machine,
    folder: &Path,
    sockets: &Path,
    program: &Program,
) -> Result<Vec<String>, String> {
    let sound = machine.has_sound.then(|| program.sound()).flatten();
    build(machine, folder, sockets, program, sound)
}

/// The words, two or more at once
#[derive(Default)]
struct Words(Vec<String>);

impl Words {
    fn add(&mut self, name: &str, value: impl Into<String>) {
        self.0.extend([name.to_owned(), value.into()]);
    }

    fn device(&mut self, value: impl Into<String>) {
        self.add("-device", value);
    }
}

fn build(
    machine: &Machine,
    folder: &Path,
    sockets: &Path,
    program: &Program,
    sound: Option<&str>,
) -> Result<Vec<String>, String> {
    let is_arm = machine.arch == Arch::Arm;
    let is_windows = machine.system == System::Windows;
    let is_linux = machine.system == System::Linux;
    let mut words = Words(vec!["-nodefaults".into(), "-no-user-config".into()]);
    words.add("-name", format!("guest={}", escape(&machine.name)));

    let mut kind = match is_arm {
        true if machine.cpus > OLD_GIC => "virt,gic-version=3".to_owned(),
        true => "virt".to_owned(),
        false => "q35".to_owned(),
    };
    if machine.is_uefi {
        let missing = tr!("The UEFI firmware for this architecture isn’t installed.");
        let (code, _) = program.firmware.as_ref().ok_or(missing)?;
        let code = json!({
            "node-name": "code", "driver": "raw", "read-only": true,
            "file": { "driver": "file", "filename": path(code)? },
        });
        let memory = json!({
            "node-name": "memory", "driver": "raw",
            "file": { "driver": "file", "filename": path(&folder.join(FIRMWARE))? },
        });
        words.add("-blockdev", code.to_string());
        words.add("-blockdev", memory.to_string());
        kind += ",pflash0=code,pflash1=memory";
    }
    words.add("-machine", kind);

    let (accelerator, processor) = match &program.speed {
        Speed::Fast("kvm") if is_windows && !is_arm => (
            "kvm",
            "host,hv_relaxed,hv_spinlocks=0x1fff,hv_vapic,hv_time",
        ),
        Speed::Fast(name) => (*name, "host"),
        // The newest one has things that are slow to imitate.
        _ if is_arm => ("tcg", "cortex-a72"),
        _ => ("tcg", "max"),
    };
    words.add("-accel", accelerator);
    words.add("-cpu", processor);
    let cpus = machine.cpus;
    words.add(
        "-smp",
        format!("cpus={cpus},sockets=1,cores={cpus},threads=1"),
    );
    words.add("-m", format!("{}M", machine.memory));
    words.add("-boot", "strict=on");
    let clock = if is_windows {
        "base=localtime"
    } else {
        "base=utc"
    };
    words.add("-rtc", clock);

    let control = escape(path(&sockets.join(CONTROL))?);
    words.add("-qmp", format!("unix:{control},server=on,wait=off"));
    words.add("-display", "none");
    let screen = escape(path(&sockets.join(SCREEN))?);
    words.add("-vnc", format!("unix:{screen},share=force-shared"));
    if program.has_sandbox {
        // What plays sound may want to be more important than others, and would end all of it if that is forbidden.
        let more = if sound.is_none() {
            ",resourcecontrol=deny"
        } else {
            ""
        };
        let rules = "on,obsolete=deny,elevateprivileges=deny,spawn=deny";
        words.add("-sandbox", format!("{rules}{more}"));
    }

    // On ARM, the CD drive is there, too, so this has to be first.
    words.device("qemu-xhci,id=usb");
    words.device("usb-tablet,bus=usb.0");
    disks(machine, folder, &mut words)?;
    if is_arm {
        words.device("usb-kbd,bus=usb.0");
    }
    let screen = match (is_arm, is_linux) {
        (false, true) if program.has("virtio-vga") => "virtio-vga",
        (false, _) => "VGA",
        // Windows has nothing for the other one.
        (true, _) if is_windows => "ramfb",
        (true, _) => "virtio-gpu-pci",
    };
    words.device(screen);

    if machine.has_network {
        let mut net = "user,id=net".to_owned();
        for port in &machine.ports {
            let (here, there) = (port.here, port.there);
            // Only this computer itself may use it.
            net += &format!(",hostfwd={}:127.0.0.1:{here}-:{there}", port.protocol());
        }
        words.add("-netdev", net);
        let card = match machine.system {
            System::Windows if !is_arm => "e1000e",
            System::Other if !is_arm => "e1000",
            _ => "virtio-net-pci",
        };
        words.device(format!("{card},netdev=net,romfile="));
    }
    if let Some(sound) = sound {
        words.add("-audiodev", format!("{sound},id=sound"));
        words.device("intel-hda");
        words.device("hda-output,audiodev=sound");
    }
    if is_linux {
        words.device("virtio-rng-pci");
    }
    if machine.has_clipboard && program.has_agent {
        let agent = "qemu-vdagent,id=agent,name=vdagent,clipboard=on,mouse=off";
        words.add("-chardev", agent);
        words.device("virtio-serial-pci");
        words.device("virtserialport,chardev=agent,name=com.redhat.spice.0");
    }
    // Others have nothing for this.
    if let Some(shared) = machine.folder.as_ref().filter(|_| is_linux) {
        let shared = escape(path(shared)?);
        let more = if machine.can_write {
            ""
        } else {
            ",readonly=on"
        };
        let how = "security_model=mapped-xattr,multidevs=remap";
        words.add(
            "-fsdev",
            format!("local,id=share,path={shared},{how}{more}"),
        );
        words.device(format!("virtio-9p-pci,fsdev=share,mount_tag={SHARE}"));
    }
    Ok(words.0)
}

fn disks(machine: &Machine, folder: &Path, words: &mut Words) -> Result<(), String> {
    let is_arm = machine.arch == Arch::Arm;
    let (disk, cd) = if machine.cd_first { (2, 1) } else { (1, 2) };
    // Whatever the file says about another one below it doesn't count.
    let file = json!({
        "node-name": "disk", "driver": "qcow2", "backing": null, "discard": "unmap",
        "file": {
            "driver": "file", "filename": path(&folder.join(&machine.disk))?, "discard": "unmap",
        },
    });
    words.add("-blockdev", file.to_string());
    let device = match machine.system {
        System::Linux => "virtio-blk-pci,drive=disk",
        System::Other if !is_arm => "ide-hd,drive=disk,bus=ide.0",
        System::Other => "virtio-blk-pci,drive=disk",
        System::Windows => "nvme,drive=disk,serial=disk",
    };
    words.device(format!("{device},bootindex={disk}"));

    let mut drive = "if=none,id=cd,media=cdrom,readonly=on".to_owned();
    if let Some(image) = &machine.cd {
        drive += &format!(",format=raw,file={}", escape(path(image)?));
    }
    words.add("-drive", drive);
    let device = match is_arm {
        true => "usb-storage,drive=cd,removable=on,bus=usb.0",
        false => "ide-cd,drive=cd,bus=ide.1",
    };
    words.device(format!("{device},bootindex={cd}"));
    Ok(())
}

/// Whether a machine can start as it is, before anything is tried
pub fn check(machine: &Machine, folder: &Path) -> Result<(), String> {
    disk::check(&folder.join(&machine.disk))?;
    if let Some(image) = machine.cd.as_ref().filter(|p| !p.is_file()) {
        let name = image.file_name().unwrap_or_default().to_string_lossy();
        return Err(tr!(
            "The disc image “{name}” is missing. Eject it or choose another one.",
            name
        ));
    }
    if let Some(shared) = machine.folder.as_ref().filter(|p| !p.is_dir()) {
        let path = shared.display();
        return Err(tr!("The shared folder “{path}” is missing.", path));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Port;

    fn program() -> Program {
        Program {
            devices: devices(
                "Display devices:\nname \"virtio-vga\", bus PCI\nname \"VGA\", bus PCI\n",
            ),
            sound: lines("Available audio drivers:\nnone\nalsa\npa\n"),
            has_agent: true,
            has_sandbox: true,
            firmware: Some(("/fw/code.fd".into(), "/fw/vars.fd".into())),
            ..Program::default()
        }
    }

    fn words(machine: &Machine, speed: &Speed) -> Vec<String> {
        let (folder, sockets) = (Path::new("/m/A, B"), Path::new("/run/x"));
        let program = Program {
            speed: speed.clone(),
            ..program()
        };
        build(machine, folder, sockets, &program, Some("pa")).unwrap()
    }

    /// The values of an option
    fn all<'a>(words: &'a [String], name: &str) -> Vec<&'a str> {
        let pairs = words.windows(2).filter(|w| w[0] == name);
        pairs.map(|w| &*w[1]).collect()
    }

    fn linux() -> Machine {
        Machine {
            name: "Debian".into(),
            ..Machine::new(System::Linux, Arch::X86, 8, 16384)
        }
    }

    #[test]
    fn versions() {
        let text = "QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1)\nCopyright (c)";
        assert_eq!(version(text).as_deref(), Some("8.2.2"));
        assert_eq!(
            version("QEMU emulator version 10.1.0\n").as_deref(),
            Some("10.1.0")
        );
        assert_eq!(version("something else"), None);
    }

    #[test]
    fn speeds() {
        let all = lines("Accelerators supported in QEMU binary:\ntcg\nkvm\n");
        assert_eq!(speed(Speed::Fast("kvm"), &all), Speed::Fast("kvm"));
        assert!(matches!(speed(Speed::Fast("hvf"), &all), Speed::Slow(_)));
        assert_eq!(speed(Speed::Different, &all), Speed::Different);
    }

    #[test]
    fn a_linux() {
        let words = words(&linux(), &Speed::Fast("kvm"));
        assert_eq!(all(&words, "-accel"), ["kvm"]);
        assert_eq!(all(&words, "-cpu"), ["host"]);
        assert_eq!(all(&words, "-machine"), ["q35,pflash0=code,pflash1=memory"]);
        assert_eq!(all(&words, "-vnc"), ["unix:/run/x/vnc,share=force-shared"]);
        let devices = all(&words, "-device");
        assert!(devices.contains(&"virtio-vga"));
        assert!(devices.contains(&"virtio-blk-pci,drive=disk,bootindex=1"));
        assert!(devices.contains(&"ide-cd,drive=cd,bus=ide.1,bootindex=2"));
        // JSON needs no doubled commas.
        let disk = all(&words, "-blockdev")[2];
        let disk: serde_json::Value = serde_json::from_str(disk).unwrap();
        assert_eq!(disk["file"]["filename"], "/m/A, B/disk.qcow2");
        assert!(disk["backing"].is_null());
        assert!(!all(&words, "-sandbox")[0].contains("resourcecontrol"));
    }

    #[test]
    fn others() {
        let windows = Machine::new(System::Windows, Arch::X86, 8, 16384);
        let on_kvm = words(&windows, &Speed::Fast("kvm"));
        assert!(all(&on_kvm, "-cpu")[0].contains("hv_time"));
        assert!(all(&on_kvm, "-device").contains(&"nvme,drive=disk,serial=disk,bootindex=1"));
        let arm = Machine {
            cd_first: true,
            ..Machine::new(System::Linux, Arch::Arm, 8, 16384)
        };
        let slow = words(&arm, &Speed::Different);
        assert_eq!(
            (all(&slow, "-accel"), all(&slow, "-cpu")),
            (vec!["tcg"], vec!["cortex-a72"])
        );
        let devices = all(&slow, "-device");
        let of = |start: &str| devices.iter().position(|d| d.starts_with(start)).unwrap();
        assert!(
            of("qemu-xhci") < of("usb-storage"),
            "the bus has to be there first"
        );
        assert!(devices[of("usb-storage")].ends_with("bootindex=1"));
    }

    #[test]
    fn nothing_gets_in_between() {
        let machine = Machine {
            name: "x,process=evil".into(),
            cd: Some("/a,if=virtio,file=b.iso".into()),
            folder: Some("/s,readonly=off".into()),
            ports: vec![Port::parse("2222:22").unwrap()],
            ..linux()
        };
        let words = words(&machine, &Speed::Fast("kvm"));
        assert_eq!(all(&words, "-name"), ["guest=x,,process=evil"]);
        assert!(all(&words, "-drive")[0].ends_with(",file=/a,,if=virtio,,file=b.iso"));
        assert!(all(&words, "-fsdev")[0].contains("path=/s,,readonly=off,security_model"));
        assert!(all(&words, "-fsdev")[0].ends_with(",readonly=on"));
        assert_eq!(
            all(&words, "-netdev"),
            ["user,id=net,hostfwd=tcp:127.0.0.1:2222-:22"]
        );
        let relative = Machine {
            cd: Some("nbd:host:1".into()),
            ..linux()
        };
        let folder = Path::new("/m");
        assert!(build(&relative, folder, folder, &program(), None).is_err());
    }

    #[test]
    fn nothing_listens_for_others() {
        let machine = Machine {
            ports: vec![Port::parse("53:53/udp").unwrap()],
            ..linux()
        };
        for word in words(&machine, &Speed::Different) {
            assert!(
                !word.contains("0.0.0.0") && !word.contains("tcp::") && !word.contains("udp::")
            );
        }
    }
}
