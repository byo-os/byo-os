//! Puts the system on a disk. Only `byo-install-system` runs this, as root. See `INSTALLER.md` for the order of things.
//!
//! All that is done goes through [`System`], so tests see it without a disk. Nothing is a shell command, so no name or password can
//! be taken for one.

use byo_kit::{formats, tr};
use std::path::{Path, PathBuf};

use crate::disks::{BIOS_BOOT, ESP, GIB, MIB};
use crate::flavor::Flavor;
use crate::plan::{DEVICES, Files, Place, Plan};

const TARGET: &str = "/run/byo-os/target";
/// The name of the unlocked disk, as in `/dev/mapper`
const UNLOCKED: &str = "byo-root";

/// The types of partitions for `/boot` and `/`, which tell others what they are for
const BOOT: &str = "bc13c2ff-59e6-4262-a352-b275fd6f7172";
const ROOT: &str = if cfg!(target_arch = "aarch64") {
    "b921b045-1df0-41c3-af44-4c6f280d3fae"
} else {
    "4f68bce3-e8cd-4db1-96e7-fbcaf984b709"
};

/// What it does to the computer
pub trait System {
    /// Run a program with this input. Returns what it has written. The error is for people.
    fn run(&mut self, program: &str, arguments: &[&str], input: &str) -> Result<String, String>;
    /// The same with variables, and it isn't an error if nobody reads what it says.
    fn run_with(
        &mut self,
        variables: &[(&str, String)],
        program: &str,
        arguments: &[&str],
        input: &str,
    ) -> Result<(), String>;
    /// Copy the image into a folder, and say how much of 100 is there
    fn unpack(&mut self, image: &Path, to: &Path, tell: &mut dyn FnMut(u8)) -> Result<(), String>;
    fn write(&mut self, path: &Path, text: &str) -> Result<(), String>;
    fn make_folder(&mut self, path: &Path) -> Result<(), String>;
    fn read(&self, path: &Path) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    fn has_uefi(&self) -> bool;
    /// How much memory there is
    fn memory(&self) -> u64;
}

/// What goes on, for whoever watches
pub enum Say {
    Step(&'static str),
    Percent(u8),
    /// Something goes on, but nobody knows for how long.
    Unknown,
}

/// The partitions of the new system
#[derive(Debug, Default, PartialEq)]
struct Parts {
    /// Whether it is new, as that of another system has to stay as it is
    esp: Option<(String, bool)>,
    boot: Option<String>,
    root: String,
}

/// A new partition for `sfdisk`, without a place, so that it comes after the one before it. Without a size, it takes the rest.
struct New {
    kind: &'static str,
    name: &'static str,
    size: Option<u64>,
}

fn new(kind: &'static str, name: &'static str, size: Option<u64>) -> New {
    New { kind, name, size }
}

/// Which partitions there have to be, and what `sfdisk` has to know for that
fn layout(plan: &Plan, has_uefi: bool) -> (Vec<New>, String) {
    let is_whole = plan.place == Place::Whole;
    let mut all = Vec::new();
    // A whole disk starts in both ways, so that it also works in another computer.
    if (is_whole || !has_uefi) && !(!is_whole && plan.disk.has_bios_boot()) {
        all.push(new(BIOS_BOOT, "bios", Some(MIB)));
    }
    if is_whole || (has_uefi && plan.disk.esp().is_none()) {
        all.push(new(ESP, "efi", Some(GIB)));
    }
    if !plan.encryption.is_empty() {
        all.push(new(BOOT, "boot", Some(GIB)));
    }
    all.push(new(ROOT, "root", None));

    let mut script = String::new();
    if is_whole {
        script += "label: gpt\n";
    }
    let (mut at, end) = match plan.place {
        // What is left at the end is up to `sfdisk`.
        Place::Whole => (MIB, None),
        Place::Free(gap) => (gap.start, Some(gap.start + gap.size)),
    };
    for part in &all {
        let size = part.size.or_else(|| Some(end? - at));
        script += &format!("start={}MiB, ", at / MIB);
        if let Some(size) = size {
            script += &format!("size={}MiB, ", size / MIB);
            at += size;
        }
        script += &format!("type={}, name=\"{}\"\n", part.kind, part.name);
    }
    (all, script)
}

/// The paths of the partitions that are new, in the order of their places. `after` is what `sfdisk --json` says.
fn new_ones(after: &str, plan: &Plan) -> Result<Vec<String>, String> {
    let after: serde_json::Value = serde_json::from_str(after).map_err(|e| e.to_string())?;
    let all = after["partitiontable"]["partitions"].as_array();
    let all = all.ok_or("The disk has no partitions after they were made")?;
    let was_there =
        |path: &str| plan.place != Place::Whole && plan.disk.parts.iter().any(|p| p.path == path);
    let mut all: Vec<(u64, String)> = all
        .iter()
        .filter_map(|p| Some((p["start"].as_u64()?, p["node"].as_str()?.to_owned())))
        .filter(|(_, path)| !was_there(path))
        .collect();
    all.sort();
    Ok(all.into_iter().map(|(_, path)| path).collect())
}

pub struct Engine<'a> {
    pub system: &'a mut dyn System,
    pub plan: &'a Plan,
    pub flavor: &'a Flavor,
    pub say: &'a mut dyn FnMut(Say),
    target: PathBuf,
}

/// The subvolumes of btrfs, with where they are in the system. Each can be put back to how it was without the others. These names
/// are what other tools for snapshots expect, too.
const VOLUMES: [(&str, &str); 3] = [("@", ""), ("@home", "home"), ("@swap", "swap")];
/// What has to be free in a partition for UEFI that others use, too. The signed ones of Ubuntu take about 6 MB.
const FOR_BOOT_LOADER: u64 = 10_000_000;
/// How they are mounted, apart from `subvol`
const HOW: &str = "compress=zstd:1,noatime";

type Done = Result<(), String>;

impl<'a> Engine<'a> {
    pub fn new(
        system: &'a mut dyn System,
        plan: &'a Plan,
        flavor: &'a Flavor,
        say: &'a mut dyn FnMut(Say),
    ) -> Self {
        Self {
            system,
            plan,
            flavor,
            say,
            target: TARGET.into(),
        }
    }

    /// All of it. Afterwards nothing is mounted any more, however it has ended. The disk has to be checked before.
    pub fn install(&mut self) -> Done {
        let result = self.do_all();
        let cleaned = self.clean();
        result.and(cleaned)
    }

    fn do_all(&mut self) -> Done {
        self.step(tr!("Preparing the disk"), 0);
        self.look_for_room()?;
        self.look_for_server()?;
        let parts = self.partition()?;
        self.format_and_mount(&parts)?;
        let swap = self.make_swap()?;
        let mut variables = self.variables(&parts);
        variables.push(("SWAP", swap.clone().unwrap_or_default()));
        if let Some(install) = self.flavor.install.clone() {
            self.step(tr!("Installing the system"), 5);
            (self.say)(Say::Unknown);
            let login = format!("{}:{}\n", self.plan.user, self.plan.password);
            let install = install.to_string_lossy().into_owned();
            self.system.run_with(&variables, &install, &[], &login)?;
            return self.take_along();
        }
        self.step(tr!("Copying the system"), 5);
        let (image, target) = (self.flavor.image.clone(), self.target.clone());
        let say = &mut *self.say;
        let tell = &mut |percent: u8| say(Say::Percent(5 + (u32::from(percent) * 75 / 100) as u8));
        self.system.unpack(&image, &target, tell)?;
        self.step(tr!("Setting up your account"), 80);
        self.configure(&parts, swap.as_deref())?;
        self.add_user()?;
        self.step(tr!("Making the disk start up"), 88);
        self.finish(&variables)?;
        self.take_along()
    }

    /// The partition of other systems that ours puts its boot loader into can be full, as Windows only makes it 100 MB large. That
    /// would only be known in the end.
    fn look_for_room(&mut self) -> Done {
        let others = self.plan.disk.esp();
        let has_to_fit = self.plan.place != Place::Whole && self.system.has_uefi();
        let Some(esp) = others.filter(|_| has_to_fit) else {
            return Ok(());
        };
        let (path, is_open) = (esp.path.clone(), esp.is_open);
        if !is_open {
            let target = self.target.clone();
            self.system.make_folder(&target)?;
            let place = target.to_string_lossy();
            self.run("mount", &["-t", "vfat", "-o", "ro", &path, &place])?;
        }
        let said = self.run("df", &["--block-size=1", "--output=avail", &path]);
        if !is_open {
            let place = self.target.to_string_lossy().into_owned();
            self.run("umount", &[&place])?;
        }
        let free = said?.lines().last().and_then(|l| l.trim().parse().ok());
        let free: u64 = free.ok_or_else(|| format!("df doesn’t say how full {path} is"))?;
        if free >= FOR_BOOT_LOADER {
            return Ok(());
        }
        let (free, needed) = (formats::bytes(free), formats::bytes(FOR_BOOT_LOADER));
        Err(tr!(
            "The partition that this computer starts from, “{path}”, is almost full. {needed} is needed there, but only {free} is available. Free up space from the other system, and try again. Nothing has been changed on the disk.",
            path,
            free,
            needed
        ))
    }

    /// Without the internet, it would only fail after the disk has been changed.
    fn look_for_server(&mut self) -> Done {
        let Some(address) = self.flavor.downloads_from.clone() else {
            return Ok(());
        };
        let server = byo_kit::web::host(&address).unwrap_or_else(|| address.clone());
        let how =
            "--silent --show-error --fail --location --max-time 20 --retry 2 --output /dev/null";
        let arguments: Vec<&str> = how.split(' ').chain(["--", &address]).collect();
        let why = tr!(
            "The system is downloaded from “{server}”, which doesn’t respond. Connect to the internet, and try again. Nothing has been changed on the disk.",
            server
        );
        self.run("curl", &arguments).map_err(|_| why).map(|_| ())
    }

    fn step(&mut self, name: &'static str, percent: u8) {
        (self.say)(Say::Step(name));
        (self.say)(Say::Percent(percent));
    }

    fn run(&mut self, program: &str, arguments: &[&str]) -> Result<String, String> {
        self.system.run(program, arguments, "")
    }

    /// A path in the new system
    fn at(&self, path: &str) -> PathBuf {
        self.target.join(path.trim_start_matches('/'))
    }

    fn partition(&mut self) -> Result<Parts, String> {
        let disk = self.plan.disk.path.as_str();
        let has_uefi = self.system.has_uefi();
        let (wanted, script) = layout(self.plan, has_uefi);
        for part in self.plan.disk.parts.iter().filter(|p| p.is_open) {
            // Where everybody else is. We hear of it, but others don't hear what is unmounted here.
            let arguments = [
                "--target=1",
                "--mount",
                "umount",
                "--all-targets",
                &part.path,
            ];
            let name = if part.label.is_empty() {
                &part.path
            } else {
                &part.label
            };
            let why =
                format!("“{name}” is still in use. Close the apps that have files of it open.");
            self.run("nsenter", &arguments).map_err(|_| why)?;
        }
        if self.plan.place == Place::Whole {
            // What is left of an old file system could be found again at the same place.
            for part in &self.plan.disk.parts {
                self.run("wipefs", &["--all", "--force", &part.path])?;
            }
            self.run("wipefs", &["--all", "--force", disk])?;
            let arguments = ["--wipe", "always", "--wipe-partitions", "always", disk];
            self.system.run("sfdisk", &arguments, &script)?;
        } else {
            let arguments = ["--append", "--wipe-partitions", "always", disk];
            self.system.run("sfdisk", &arguments, &script)?;
        }
        self.run("udevadm", &["settle", "--timeout=30"])?;
        let after = self.run("sfdisk", &["--json", disk])?;
        let paths = new_ones(&after, self.plan)?;
        if paths.len() != wanted.len() {
            return Err("The partitions of the disk aren’t what they should be".to_owned());
        }
        let mut parts = Parts::default();
        for (new, path) in wanted.iter().zip(paths) {
            match new.kind {
                ESP => parts.esp = Some((path, true)),
                BOOT => parts.boot = Some(path),
                ROOT => parts.root = path,
                _ => {}
            }
        }
        if parts.esp.is_none() && has_uefi {
            let own = self.plan.disk.esp();
            parts.esp = own.map(|p| (p.path.clone(), false));
        }
        Ok(parts)
    }

    fn format_and_mount(&mut self, parts: &Parts) -> Done {
        let mut root = parts.root.clone();
        if !self.plan.encryption.is_empty() {
            let password = &self.plan.encryption;
            let format = [
                "luksFormat",
                "--batch-mode",
                "--type",
                "luks2",
                "--key-file",
                "-",
                &root,
            ];
            self.system.run("cryptsetup", &format, password)?;
            let open = ["open", "--key-file", "-", &root, UNLOCKED];
            self.system.run("cryptsetup", &open, password)?;
            root = format!("/dev/mapper/{UNLOCKED}");
        }
        match self.plan.files {
            Files::Ext4 => {
                self.run("mkfs.ext4", &["-q", "-F", "-L", "byo-root", &root])?;
                self.mount("ext4", &root, "")?;
            }
            Files::Btrfs => self.make_volumes(&root)?,
        }
        if let Some(boot) = &parts.boot {
            self.run("mkfs.ext4", &["-q", "-F", "-L", "byo-boot", boot])?;
            self.mount("ext4", boot, "boot")?;
        }
        if let Some((esp, is_new)) = &parts.esp {
            if *is_new {
                self.run("mkfs.vfat", &["-F", "32", "-n", "EFI", esp])?;
            }
            // What is in there only concerns root, such as the seed for random numbers.
            let place = self.at("boot/efi");
            self.system.make_folder(&place)?;
            let place = place.to_string_lossy();
            let how = ["-t", "vfat", "-o", "umask=0077", esp, &place];
            self.run("mount", &how)?;
        }
        Ok(())
    }

    fn make_volumes(&mut self, root: &str) -> Done {
        self.run(
            "mkfs.btrfs",
            &["--quiet", "--force", "--label", "byo-root", root],
        )?;
        self.mount("btrfs", root, "")?;
        for (name, _) in VOLUMES {
            let path = self.at(name).to_string_lossy().into_owned();
            self.run("btrfs", &["subvolume", "create", &path])?;
        }
        let target = self.target.to_string_lossy().into_owned();
        self.run("umount", &[&target])?;
        for (name, place) in VOLUMES {
            let place = self.at(place);
            self.system.make_folder(&place)?;
            let how = format!("subvol={name},{HOW}");
            let place = place.to_string_lossy();
            self.run("mount", &["-t", "btrfs", "-o", &how, root, &place])?;
        }
        Ok(())
    }

    /// A file for swapping, if there is enough space for one. Returns where it is in the new system.
    fn make_swap(&mut self) -> Result<Option<String>, String> {
        let Some(size) = swap(self.system.memory(), self.size()) else {
            return Ok(None);
        };
        let size = size.to_string();
        let path = match self.plan.files {
            // In a subvolume of its own, as there can't be a snapshot of one with a file that is swapped to
            Files::Btrfs => "/swap/swapfile",
            Files::Ext4 => "/swapfile",
        };
        let file = self.at(path).to_string_lossy().into_owned();
        if self.plan.files == Files::Btrfs {
            // It can't be compressed or copied when it is written to, which this takes care of.
            let make = ["filesystem", "mkswapfile", "--size", &size, &file];
            self.run("btrfs", &make)?;
        } else {
            self.run("fallocate", &["--length", &size, &file])?;
            self.run("chmod", &["600", &file])?;
            self.run("mkswap", &[&file])?;
        }
        Ok(Some(path.to_owned()))
    }

    /// The kind has to be said, as `mount` would ask udev, which may not have heard yet of what was just made.
    fn mount(&mut self, kind: &str, device: &str, place: &str) -> Done {
        let place = self.at(place);
        self.system.make_folder(&place)?;
        self.run("mount", &["-t", kind, device, &place.to_string_lossy()])?;
        Ok(())
    }

    fn uuid(&mut self, device: &str) -> Result<String, String> {
        let arguments = [
            "--probe",
            "--match-tag",
            "UUID",
            "--output",
            "value",
            device,
        ];
        let uuid = self.run("blkid", &arguments)?.trim().to_owned();
        match uuid.is_empty() {
            true => Err(format!("{device} has no UUID")),
            false => Ok(uuid),
        }
    }

    fn write(&mut self, path: &str, text: &str) -> Done {
        let path = self.at(path);
        self.system.write(&path, text)
    }

    /// What is different on each computer
    fn configure(&mut self, parts: &Parts, swap: Option<&str>) -> Done {
        let plan = self.plan;
        let mut fstab = "# <device> <folder> <type> <options> <dump> <check>\n".to_owned();
        let root = self.uuid(&parts.root)?;
        let root = match plan.encryption.is_empty() {
            true => format!("UUID={root}"),
            false => {
                let line = format!("{UNLOCKED} UUID={root} none luks,discard\n");
                self.write("etc/crypttab", &line)?;
                format!("/dev/mapper/{UNLOCKED}")
            }
        };
        match plan.files {
            Files::Ext4 => {
                fstab += &format!("{root} / ext4 defaults,errors=remount-ro 0 1\n");
            }
            Files::Btrfs => {
                for (name, place) in VOLUMES {
                    fstab += &format!("{root} /{place} btrfs subvol={name},{HOW} 0 0\n");
                }
            }
        }
        if let Some(boot) = &parts.boot {
            let uuid = self.uuid(boot)?;
            fstab += &format!("UUID={uuid} /boot ext4 defaults 0 2\n");
        }
        if let Some((esp, _)) = &parts.esp {
            let uuid = self.uuid(esp)?;
            fstab += &format!("UUID={uuid} /boot/efi vfat umask=0077 0 1\n");
        }
        if let Some(swap) = swap {
            fstab += &format!("{swap} none swap sw 0 0\n");
        }
        self.write("etc/fstab", &fstab)?;

        self.write("etc/hostname", &format!("{}\n", plan.computer))?;
        let hosts = format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost ip6-localhost ip6-loopback\n",
            plan.computer
        );
        self.write("etc/hosts", &hosts)?;
        self.write(
            "etc/locale.conf",
            &format!("LANG={}.UTF-8\n", plan.language),
        )?;
        let zone = format!("../usr/share/zoneinfo/{}", plan.time_zone);
        if !self
            .system
            .exists(&self.at(&format!("usr/share/zoneinfo/{}", plan.time_zone)))
        {
            return Err(format!("There is no time zone “{}”", plan.time_zone));
        }
        let place = self.at("etc/localtime");
        self.run("ln", &["-sfn", &zone, &place.to_string_lossy()])?;
        // The first start makes a new one. With that of the image, all computers would be the same one for others.
        self.write("etc/machine-id", "")?;
        let root = self.target.clone();
        set_keyboard(self.system, &root, &plan.keyboard)?;
        if plan.logs_in {
            let config = self.at("etc/byo-os/greetd.toml");
            let text = self.system.read(&config).unwrap_or_default();
            let text = with_login(&text, &plan.user);
            self.system.write(&config, &text)?;
        }
        Ok(())
    }

    /// How large the partition for the system is
    fn size(&self) -> u64 {
        match self.plan.place {
            Place::Whole => self.plan.disk.size,
            Place::Free(gap) => gap.size,
        }
    }

    fn chroot(&mut self, program: &[&str], input: &str) -> Result<String, String> {
        let target = self.target.to_string_lossy().into_owned();
        let mut arguments = vec![target.as_str()];
        arguments.extend(program);
        self.system.run("chroot", &arguments, input)
    }

    fn add_user(&mut self) -> Done {
        let groups = self.system.read(&self.at("etc/group")).unwrap_or_default();
        let is_there = |name: &&String| {
            let mut all = groups.lines().filter_map(|l| l.split(':').next());
            all.any(|group| group == name.as_str())
        };
        let wanted = self.flavor.groups.iter().filter(is_there);
        let groups: Vec<&str> = wanted.map(String::as_str).collect();
        let groups = groups.join(",");
        let plan = self.plan;
        let mut add = vec!["useradd", "--create-home", "--shell", "/bin/bash"];
        add.extend(["--comment", &plan.full_name]);
        if !groups.is_empty() {
            add.extend(["--groups", &groups]);
        }
        add.extend(["--", &plan.user]);
        self.chroot(&add, "")?;
        self.chroot(&["chpasswd"], &format!("{}:{}\n", plan.user, plan.password))?;
        Ok(())
    }

    /// What `finish` and `install` have to know
    fn variables(&self, parts: &Parts) -> Vec<(&'static str, String)> {
        let plan = self.plan;
        let (layout, variant) = plan.layout();
        let yes = |is: bool| if is { "1" } else { "0" }.to_owned();
        vec![
            ("TARGET", self.target.to_string_lossy().into_owned()),
            ("DISK", plan.disk.path.clone()),
            ("UEFI", yes(self.system.has_uefi())),
            // Then there is a place for both kinds of boot loaders.
            ("WHOLE_DISK", yes(plan.place == Place::Whole)),
            (
                "ENCRYPTED",
                match plan.encryption.is_empty() {
                    true => String::new(),
                    false => parts.root.clone(),
                },
            ),
            ("FILES", plan.files.name().to_owned()),
            ("LANGUAGE", plan.language.clone()),
            ("KEYBOARD_LAYOUT", layout.to_owned()),
            ("KEYBOARD_VARIANT", variant.to_owned()),
            ("TIME_ZONE", plan.time_zone.clone()),
            ("COMPUTER", plan.computer.clone()),
            ("FULL_NAME", plan.full_name.clone()),
            ("ACCOUNT", plan.user.clone()),
            ("LOGS_IN", yes(plan.logs_in)),
        ]
    }

    fn finish(&mut self, variables: &[(&str, String)]) -> Done {
        for (kind, place) in [
            ("/dev", "dev"),
            ("/proc", "proc"),
            ("/sys", "sys"),
            ("/run/udev", "run/udev"),
        ] {
            let place = self.at(place);
            self.system.make_folder(&place)?;
            self.run(
                "mount",
                &["--rbind", "--make-rslave", kind, &place.to_string_lossy()],
            )?;
        }
        let target = self.target.to_string_lossy().into_owned();
        let finish = self.flavor.finish.to_string_lossy().into_owned();
        let arguments = [target.as_str(), finish.as_str()];
        self.system.run_with(variables, "chroot", &arguments, "")?;
        (self.say)(Say::Percent(98));
        Ok(())
    }

    /// Copy what comes along from the live system into the new home folder, and have all of it on the disk
    fn take_along(&mut self) -> Done {
        if !self.plan.taken.is_empty() {
            let users = self.system.read(&self.at("etc/passwd")).unwrap_or_default();
            let (owner, home) = home_of(&users, &self.plan.user).ok_or(
                "The new account has no home folder, so your devices account can’t go there",
            )?;
            let home = self.at(home);
            for taken in &self.plan.taken {
                let to = home.join(&taken.to);
                if let Some(folder) = to.parent() {
                    self.system.make_folder(folder)?;
                }
                let (from, to) = (taken.from.to_string_lossy(), to.to_string_lossy());
                let how = ["--recursive", "--no-dereference", "--preserve=mode"];
                let copy = [&how[..], &["--no-target-directory", "--", &from, &to]].concat();
                self.run("cp", &copy)?;
                // These two are only about the program that runs here.
                let (lock, moved) = (format!("{to}/lock"), format!("{to}/moved"));
                if taken.to == DEVICES {
                    self.run("rm", &["--force", "--", &lock, &moved])?;
                }
            }
            // The home folder is new, so there is nothing else in it.
            let home = home.to_string_lossy().into_owned();
            self.run("chown", &["--recursive", "--no-dereference", &owner, &home])?;
        }
        self.run("sync", &[])?;
        Ok(())
    }

    fn clean(&mut self) -> Done {
        let target = self.target.to_string_lossy().into_owned();
        let mounts = self.system.read(Path::new("/proc/self/mounts"));
        let is_mounted = mounts.is_some_and(|m| m.contains(&format!(" {target} ")));
        if is_mounted {
            self.run("umount", &["--recursive", &target])?;
        }
        if self.system.exists(&Path::new("/dev/mapper").join(UNLOCKED)) {
            self.run("cryptsetup", &["close", UNLOCKED])?;
        }
        Ok(())
    }
}

/// The numbers of an account as `chown` takes them, and its home folder, from `/etc/passwd`
fn home_of<'a>(users: &'a str, name: &str) -> Option<(String, &'a str)> {
    let fields = |line: &'a str| line.split(':').collect::<Vec<_>>();
    let line = users.lines().map(fields).find(|f| f[0] == name)?;
    let (user, group) = (line.get(2)?, line.get(3)?);
    let home = line.get(5).filter(|home| home.starts_with("/home/"))?;
    Some((format!("{user}:{group}"), home))
}

/// How large the swap file should be: as much as there is memory, but not more than 8 GB or a sixteenth of the disk
fn swap(memory: u64, disk: u64) -> Option<u64> {
    let size = memory.min(8 * GIB).min(disk / 16) / MIB * MIB;
    (size >= GIB / 2).then_some(size)
}

/// The configuration of greetd with someone who is logged in when the computer starts
fn with_login(config: &str, user: &str) -> String {
    let kept = config
        .split("\n[initial_session]")
        .next()
        .unwrap_or_default();
    format!(
        "{}\n\n[initial_session]\ncommand = \"byo-session\"\nuser = \"{user}\"\n",
        kept.trim_end()
    )
}

/// Set the keyboard layout of a system, in the file that it has for that. Debian has one of its own. That of systemd is only a
/// link to it there, which is made again at each start, so nothing may be written in its place. `byo-session` reads either.
pub fn set_keyboard(system: &mut dyn System, root: &Path, keyboard: &str) -> Done {
    let debian = root.join("etc/default/keyboard");
    let is_debian = system.exists(&root.join("etc/debian_version"));
    let is_debian = is_debian || system.exists(&debian);
    let file = match is_debian {
        true => debian,
        false => root.join("etc/vconsole.conf"),
    };
    let old = system.read(&file).unwrap_or_default();
    let (layout, variant) = crate::plan::split_layout(keyboard);
    let ours = ["XKBLAYOUT=", "XKBVARIANT=", "KEYMAP="];
    let kept = old
        .lines()
        .filter(|l| !ours.iter().any(|o| l.starts_with(o)));
    let mut text: String = kept.flat_map(|l| [l, "\n"]).collect();
    text += &format!("XKBLAYOUT=\"{layout}\"\nXKBVARIANT=\"{variant}\"\n");
    // Debian makes that of the console from the same names by itself.
    if !is_debian
        && let Some(names) = system.read(&root.join("usr/share/systemd/kbd-model-map"))
        && let Some(keymap) = keymap_for(&names, layout, variant)
    {
        text += &format!("KEYMAP=\"{keymap}\"\n");
    }
    system.write(&file, &text)
}

/// What a layout is called on the console, where it has another name, from the table of systemd: that, the layout, the model
/// and the variant. If the variant isn't there, the layout without one is closer than that of the US.
fn keymap_for<'a>(table: &'a str, layout: &str, variant: &str) -> Option<&'a str> {
    let rows = table.lines().filter(|l| !l.starts_with('#'));
    let find = |variant: &str| {
        rows.clone().find_map(|row| {
            let mut words = row.split_whitespace();
            let (name, layouts, _, other) =
                (words.next()?, words.next()?, words.next()?, words.next()?);
            let is_it = layouts.split(',').next() == Some(layout) && other == variant;
            is_it.then_some(name)
        })
    };
    find(if variant.is_empty() { "-" } else { variant }).or_else(|| find("-"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::plan::{Taken, tests::plan};

    /// Writes down what would be done
    #[derive(Default)]
    struct Invented {
        log: Vec<String>,
        files: HashMap<PathBuf, String>,
        has_uefi: bool,
        after: String,
        /// What fails
        bad: &'static str,
        /// Almost nothing is free in the partition for UEFI.
        is_full: bool,
    }

    impl System for Invented {
        fn run(
            &mut self,
            program: &str,
            arguments: &[&str],
            input: &str,
        ) -> Result<String, String> {
            let command = format!("{program} {}", arguments.join(" "));
            if !self.bad.is_empty() && command.contains(self.bad) {
                return Err("bad".into());
            }
            let input = match input.is_empty() {
                true => String::new(),
                false => format!(" < {input}"),
            };
            self.log.push(format!("{command}{input}"));
            Ok(match (program, arguments) {
                ("sfdisk", ["--json", _]) => self.after.clone(),
                ("df", _) if self.is_full => "Avail\n 2097152\n".into(),
                ("df", _) => "   Avail\n52428800\n".into(),
                ("blkid", [.., device]) => format!("uuid-of-{}\n", &device[5..]),
                _ => String::new(),
            })
        }
        fn run_with(
            &mut self,
            variables: &[(&str, String)],
            program: &str,
            arguments: &[&str],
            input: &str,
        ) -> Result<(), String> {
            let all = variables.iter().map(|(n, v)| format!("{n}={v}"));
            self.log.push(all.collect::<Vec<_>>().join(" "));
            self.run(program, arguments, input).map(|_| ())
        }
        fn unpack(
            &mut self,
            image: &Path,
            to: &Path,
            tell: &mut dyn FnMut(u8),
        ) -> Result<(), String> {
            tell(100);
            self.log
                .push(format!("unpack {} {}", image.display(), to.display()));
            Ok(())
        }
        fn write(&mut self, path: &Path, text: &str) -> Result<(), String> {
            self.files.insert(path.to_owned(), text.to_owned());
            Ok(())
        }
        fn make_folder(&mut self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn read(&self, path: &Path) -> Option<String> {
            if path == Path::new("/proc/self/mounts") {
                return Some(format!("/dev/x {TARGET} ext4 rw 0 0\n"));
            }
            self.files.get(path).cloned()
        }
        fn exists(&self, path: &Path) -> bool {
            let path = path.to_string_lossy();
            path.contains("zoneinfo") || path.ends_with("etc/default/keyboard")
        }
        fn has_uefi(&self) -> bool {
            self.has_uefi
        }
        fn memory(&self) -> u64 {
            16 * GIB
        }
    }

    #[test]
    fn layouts_on_the_console() {
        let table = "# name\tlayout\nsg ch pc105 de_nodeadkeys x de-CH\nde de pc105 - x de\n\
                     de-latin1 de pc105 - x -\nde-latin1-nodeadkeys de pc105 nodeadkeys x -\nru ru,us pc105 - x ru\n";
        let name = |layout, variant| keymap_for(table, layout, variant);
        assert_eq!(name("de", ""), Some("de"));
        assert_eq!(name("de", "nodeadkeys"), Some("de-latin1-nodeadkeys"));
        assert_eq!(name("de", "neo"), Some("de"));
        assert_eq!(name("ru", ""), Some("ru"));
        assert_eq!((name("ch", "fr"), name("xx", "")), (None, None));
    }

    fn flavor() -> Flavor {
        crate::flavor::read(
            "image = '/live.img'\nfinish = '/usr/lib/finish'\ngroups = ['sudo', 'no']",
        )
        .unwrap()
    }

    fn after(nodes: &[(u64, &str)]) -> String {
        let all = nodes
            .iter()
            .map(|(s, n)| format!("{{\"node\":\"{n}\",\"start\":{s}}}"));
        let all: Vec<String> = all.collect();
        format!(
            "{{\"partitiontable\":{{\"partitions\":[{}]}}}}",
            all.join(",")
        )
    }

    fn install(plan: &Plan, system: &mut Invented) -> Done {
        system.files.insert(
            format!("{TARGET}/etc/group").into(),
            "root:x:0:\nsudo:x:27:\n".into(),
        );
        let mut percents = Vec::new();
        let mut say = |s| {
            if let Say::Percent(p) = s {
                percents.push(p);
            }
        };
        let done = Engine::new(system, plan, &flavor(), &mut say).install();
        assert!(percents.is_sorted());
        done
    }

    fn file<'a>(system: &'a Invented, path: &str) -> &'a str {
        &system.files[&Path::new(TARGET).join(path)]
    }

    #[test]
    fn a_whole_disk() {
        let mut system = Invented {
            // Not in the order of their places
            after: after(&[
                (4096, "/dev/nvme0n1p2"),
                (2048, "/dev/nvme0n1p1"),
                (9999, "/dev/nvme0n1p3"),
            ]),
            ..Invented::default()
        };
        let mut plan = plan();
        plan.logs_in = true;
        plan.disk.parts[1].is_open = true;
        system.files.insert(
            format!("{TARGET}/etc/byo-os/greetd.toml").into(),
            "[default_session]\nuser = \"greeter\"\n".into(),
        );
        install(&plan, &mut system).unwrap();
        let log = system.log.join("\n");
        for part in [
            "nsenter --target=1 --mount umount --all-targets /dev/nvme0n1p2\nwipefs --all --force /dev/nvme0n1p1\n",
            "label: gpt\nstart=1MiB, size=1MiB, type=21686148",
            "start=2MiB, size=1024MiB, type=c12a7328",
            "start=1026MiB, type=4f68bce3",
            "mkfs.btrfs --quiet --force --label byo-root /dev/nvme0n1p3\nmount -t btrfs /dev/nvme0n1p3 /run/byo-os/target/",
            "btrfs subvolume create /run/byo-os/target/@home\n",
            "umount /run/byo-os/target\nmount -t btrfs -o subvol=@,compress=zstd:1,noatime /dev/nvme0n1p3 /run/byo-os/target/\n",
            "btrfs filesystem mkswapfile --size 8589934592 /run/byo-os/target/swap/swapfile",
            "mkfs.vfat -F 32 -n EFI /dev/nvme0n1p2",
            "unpack /live.img /run/byo-os/target",
            "--comment Ana Silva --groups sudo -- ana",
            "chpasswd < ana:a'b\"$c\n",
            "UEFI=0 WHOLE_DISK=1 ENCRYPTED= FILES=btrfs LANGUAGE=pt_PT KEYBOARD_LAYOUT=pt KEYBOARD_VARIANT=nodeadkeys",
            "chroot /run/byo-os/target /usr/lib/finish",
        ] {
            #[cfg(target_arch = "aarch64")]
            let part = &part.replace("4f68bce3", "b921b045");
            assert!(log.contains(part), "{part} in {log}");
        }
        assert!(log.ends_with("umount --recursive /run/byo-os/target"));
        let fstab = file(&system, "etc/fstab");
        let home = "UUID=uuid-of-nvme0n1p3 /home btrfs subvol=@home,compress=zstd:1,noatime 0 0\n";
        assert!(fstab.contains("UUID=uuid-of-nvme0n1p3 / btrfs subvol=@,") && fstab.contains(home));
        assert!(fstab.contains("UUID=uuid-of-nvme0n1p2 /boot/efi vfat"));
        assert!(fstab.contains("/swap/swapfile none swap"));
        assert!(
            file(&system, "etc/default/keyboard")
                .contains("XKBLAYOUT=\"pt\"\nXKBVARIANT=\"nodeadkeys\"")
        );
        let greetd = file(&system, "etc/byo-os/greetd.toml");
        assert!(greetd.starts_with("[default_session]") && greetd.ends_with("user = \"ana\"\n"));
        // Once more changes nothing.
        assert_eq!(with_login(greetd, "ana"), greetd);
    }

    #[test]
    fn nothing_changes_without_the_server() {
        let text = "install = '/install'\ndownloads-from = 'https://packages.example/info'";
        let flavor = crate::flavor::read(text).unwrap();
        let plan = plan();
        let mut system = Invented {
            bad: "https://packages.example/info",
            ..Invented::default()
        };
        let why = Engine::new(&mut system, &plan, &flavor, &mut |_| ()).install();
        assert!(why.unwrap_err().contains("“packages.example”"));
        let log = system.log.join("\n");
        assert!(!log.contains("sfdisk") && !log.contains("wipefs"), "{log}");
    }

    #[test]
    fn nothing_changes_if_the_boot_loader_has_no_room() {
        let mut plan = plan();
        plan.place = Place::Free(plan.disk.gap().unwrap());
        let mut system = Invented {
            has_uefi: true,
            is_full: true,
            ..Invented::default()
        };
        let why = install(&plan, &mut system).unwrap_err();
        assert!(why.contains("/dev/nvme0n1p1"), "{why}");
        let log = system.log.join("\n");
        assert!(log.contains("mount -t vfat -o ro /dev/nvme0n1p1"), "{log}");
        assert!(!log.contains("sfdisk") && !log.contains("mkfs"), "{log}");
    }

    #[test]
    fn next_to_another_system() {
        let mut plan = plan();
        plan.place = Place::Free(plan.disk.gap().unwrap());
        plan.encryption = "secret".into();
        plan.files = Files::Ext4;
        let mut system = Invented {
            has_uefi: true,
            after: after(&[
                (2048, "/dev/nvme0n1p1"),
                (206848, "/dev/nvme0n1p2"),
                (390832128, "/dev/nvme0n1p3"),
                (392929280, "/dev/nvme0n1p4"),
            ]),
            ..Invented::default()
        };
        install(&plan, &mut system).unwrap();
        let log = system.log.join("\n");
        // What was there isn't touched, and its boot loaders stay.
        assert!(
            !log.contains("wipefs") && !log.contains("label: gpt") && !log.contains("mkfs.vfat")
        );
        assert!(!log.contains("/dev/nvme0n1p2"));
        assert!(log.contains("sfdisk --append"));
        assert!(
            log.contains("mount -t vfat -o umask=0077 /dev/nvme0n1p1 /run/byo-os/target/boot/efi")
        );
        assert!(log.contains("mkfs.ext4 -q -F -L byo-boot /dev/nvme0n1p3"));
        assert!(log.contains("--key-file - /dev/nvme0n1p4 < secret"));
        assert!(log.contains("mkfs.ext4 -q -F -L byo-root /dev/mapper/byo-root"));
        assert_eq!(
            file(&system, "etc/crypttab"),
            "byo-root UUID=uuid-of-nvme0n1p4 none luks,discard\n"
        );
        let fstab = file(&system, "etc/fstab");
        assert!(
            fstab.contains("/dev/mapper/byo-root / ext4") && fstab.contains("\n/swapfile none")
        );
        // The passwords are only ever an input.
        let commands = system.log.iter().map(|l| l.split(" < ").next().unwrap());
        assert!(
            !commands
                .into_iter()
                .any(|c| c.contains("secret") || c.contains("a'b"))
        );
    }

    #[test]
    fn free_space_ends_where_it_should() {
        let mut plan = plan();
        let gap = plan.disk.gap().unwrap();
        plan.place = Place::Free(gap);
        let (_, script) = layout(&plan, false);
        let number = |line: &str, name: &str| -> u64 {
            let (_, rest) = line.split_once(name).unwrap();
            rest.split("MiB").next().unwrap().parse().unwrap()
        };
        let last = script.lines().last().unwrap();
        let end = number(last, "start=") + number(last, "size=");
        assert_eq!(end * MIB, gap.start + gap.size);
        assert_eq!(
            number(script.lines().next().unwrap(), "start=") * MIB,
            gap.start
        );
    }

    #[test]
    fn it_cleans_up_after_an_error() {
        let mut system = Invented {
            after: after(&[(1, "/dev/a1"), (2, "/dev/a2"), (3, "/dev/a3")]),
            bad: "useradd",
            ..Invented::default()
        };
        assert_eq!(install(&plan(), &mut system), Err("bad".into()));
        assert!(system.log.last().unwrap().starts_with("umount"));
        // Something else has made partitions in the meantime.
        let mut system = Invented {
            after: after(&[(1, "/dev/a1")]),
            ..Invented::default()
        };
        assert!(install(&plan(), &mut system).is_err());
        assert!(!system.log.join("\n").contains("mkfs"));
    }

    #[test]
    fn what_comes_along() {
        let mut system = Invented {
            after: after(&[(1, "/dev/a1"), (2, "/dev/a2"), (3, "/dev/a3")]),
            ..Invented::default()
        };
        let mut plan = plan();
        plan.taken.push(Taken {
            from: "/home/live/.local/state/byo-os/devices".into(),
            to: DEVICES.into(),
        });
        // Without an account, there is no place for it.
        assert!(install(&plan, &mut system).is_err());
        let users = "root:x:0:0::/root:/bin/sh\nana:x:1000:1001:Ana:/home/ana:/bin/bash\n";
        system
            .files
            .insert(format!("{TARGET}/etc/passwd").into(), users.into());
        system.log.clear();
        install(&plan, &mut system).unwrap();
        let log = system.log.join("\n");
        let copied = log.find("-- /home/live/.local/state/byo-os/devices /run/byo-os/target/home/ana/.local/state/byo-os/devices");
        let owned =
            log.find("chown --recursive --no-dereference 1000:1001 /run/byo-os/target/home/ana\n");
        let synced = log.rfind("sync");
        assert!(
            copied.is_some() && copied < owned && owned < synced,
            "{log}"
        );
        assert_eq!(home_of(users, "root"), None);
        assert_eq!(home_of(users, "an"), None);
    }

    #[test]
    fn swap_files() {
        assert_eq!(swap(16 * GIB, 500 * GIB), Some(8 * GIB));
        assert_eq!(swap(4 * GIB, 500 * GIB), Some(4 * GIB));
        assert_eq!(swap(4 * GIB, 32 * GIB), Some(2 * GIB));
        assert_eq!(swap(GIB / 4, 32 * GIB), None);
    }
}
