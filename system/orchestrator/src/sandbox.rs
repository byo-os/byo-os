//! What a program can reach on this computer besides us: files, networks and other programs.
//!
//! On Linux, that is Landlock for files and seccomp for everything that needs a socket or a
//! system call that only few programs need. Neither takes any rights. If the system doesn't have
//! one of them, the program runs without it, and [`Report`] says so, for the log and the settings.
//! On macOS, it is `sandbox-exec`, if someone has turned that on. See `SANDBOX.md`.

use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use mac as system;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use none as system;

/// Variables that say where others are who could do something for a program
#[cfg(not(target_os = "wasi"))]
const WAYS_OUT: [&str; 6] = [
    "BYO_SOCKET",
    "DBUS_SESSION_BUS_ADDRESS",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "SSH_AUTH_SOCK",
    "XAUTHORITY",
];

/// `[sandbox.name]` in the configuration. Folders can begin with `$HOME`, `$DATA`, `$SHARE` or `$ASSETS`,
/// and have `$NAME` in them, what the program is called without `byo-`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profile {
    /// Folders that it can read besides those of the system
    read: Vec<String>,
    /// Folders that it can change. They are made if they aren't there.
    write: Vec<String>,
}

/// What one program gets
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub program: PathBuf,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub has_network: bool,
}

/// What of a sandbox there is on this system
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub keeps: Vec<&'static str>,
    pub lacks: Vec<&'static str>,
}

impl Report {
    pub fn state(&self) -> &'static str {
        match (self.keeps.is_empty(), self.lacks.is_empty()) {
            (_, true) => "on",
            (false, false) => "partly",
            (true, false) => "none",
        }
    }

    #[cfg(unix)]
    fn note(&mut self, what: &'static str, is_kept: bool) {
        match is_kept {
            true => self.keeps.push(what),
            false => self.lacks.push(what),
        }
    }
}

/// Files of the person, networks, and programs that aren't ours
const FILES: &str = "files";
const NETWORK: &str = "network";
const PROGRAMS: &str = "programs";

/// Where programs keep what is theirs
pub fn data_folder() -> Option<PathBuf> {
    let absolute = |name| {
        let folder = std::env::var_os(name).map(PathBuf::from);
        folder.filter(|f| f.is_absolute())
    };
    absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))
}

impl Profile {
    /// What a program gets with it. `has_files` is for all of those of the person.
    pub fn plan(&self, program: &Path, has_files: bool, has_network: bool) -> Plan {
        let name = program.file_name().and_then(|n| n.to_str());
        let name = name.unwrap_or_default().trim_start_matches("byo-");
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let start = |word: &str| match word {
            "$HOME" => home.clone(),
            "$DATA" => data_folder(),
            "$ASSETS" => assets(program),
            "$SHARE" => share(program),
            word => Some(PathBuf::from(word)),
        };
        let folder = |text: &String| {
            let text = text.replace("$NAME", name);
            let (first, rest) = match text.split_once('/') {
                Some(parts) if text.starts_with('$') => parts,
                _ => (text.as_str(), ""),
            };
            let mut path = start(first)?;
            if !rest.is_empty() {
                path.push(rest);
            }
            path.is_absolute().then_some(path)
        };
        let folders = |all: &[String]| all.iter().filter_map(folder).collect::<Vec<_>>();
        let mut write = folders(&self.write);
        for path in &write {
            if let Err(e) = make_folder(path) {
                tracing::warn!("can't make {}: {e}", path.display());
            }
        }
        if has_files {
            write.extend(home.clone().filter(|h| h.is_absolute()));
            write.extend(["/media", "/run/media", "/mnt", "/Volumes"].map(PathBuf::from));
        }
        Plan {
            program: program.to_owned(),
            read: folders(&self.read),
            write,
            has_network,
        }
    }
}

/// Our own pictures and so on, also if the program runs from where it was built
fn assets(program: &Path) -> Option<PathBuf> {
    let built = || {
        let program = program.canonicalize().ok()?;
        let mut all = program.ancestors().map(|f| f.join("assets"));
        all.find(|f| f.join("nudge").is_dir())
    };
    std::env::var_os("BYO_ASSETS")
        .map(PathBuf::from)
        .or_else(built)
}

/// Where data for our programs is installed, which is next to their folder: `/usr/share` for `/usr/bin`
fn share(program: &Path) -> Option<PathBuf> {
    let program = program.canonicalize().ok()?;
    Some(program.ancestors().nth(2)?.join("share"))
}

fn make_folder(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Whether a program has a sandbox of its own already, which ours would only break
pub fn has_its_own(program: &Path) -> bool {
    let name = program.file_name().and_then(|n| n.to_str());
    matches!(name, Some("flatpak" | "bwrap" | "snap" | "firejail"))
        || program.components().any(|c| c.as_os_str() == "flatpak")
}

/// All that is needed to start a program in a sandbox
pub struct Sandbox {
    pub program: PathBuf,
    /// What comes before its arguments
    pub arguments: Vec<String>,
    pub report: Report,
    #[cfg_attr(target_os = "wasi", allow(dead_code))]
    ready: system::Ready,
}

impl Sandbox {
    /// `is_on_mac` is for `mac-sandbox` in the configuration.
    pub fn new(plan: &Plan, is_on_mac: bool) -> Self {
        system::prepare(plan, is_on_mac)
    }

    /// Have a command run in it. This has to come after its variables.
    #[cfg(not(target_os = "wasi"))]
    pub fn apply(&self, command: &mut tokio::process::Command) {
        for name in WAYS_OUT {
            command.env_remove(name);
        }
        self.ready.apply(command);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::Arc;

    use libc::{c_int, c_long, c_uint, c_ulong};

    use super::*;

    // What one can do with files, as in `linux/landlock.h`
    const EXECUTE: u64 = 1;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    /// Remove, and make anything except for devices
    const CHANGE_DIR: u64 = 1 << 4 | 1 << 5 | 1 << 7 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 12;
    /// All that the first version knows
    const FIRST: u64 = (1 << 13) - 1;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    const DEVICE: u64 = 1 << 15;
    /// What there is for something that isn't a folder
    const FOR_FILES: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | DEVICE;

    const READ: u64 = READ_FILE | READ_DIR;
    const RUN: u64 = READ | EXECUTE;
    const WRITE: u64 = READ | WRITE_FILE | CHANGE_DIR | REFER | TRUNCATE;

    /// What every program needs, and nobody has put there for themselves
    const SYSTEM: [&str; 11] = [
        "/usr",
        "/lib",
        "/lib32",
        "/lib64",
        "/bin",
        "/sbin",
        "/nix/store",
        "/gnu/store",
        "/run/current-system",
        "/etc",
        "/sys/devices/system/cpu",
    ];
    const DEVICES: [(&str, u64); 5] = [
        ("/dev/null", READ_FILE | WRITE_FILE),
        ("/dev/full", READ_FILE | WRITE_FILE),
        ("/dev/zero", READ_FILE),
        ("/dev/random", READ_FILE),
        ("/dev/urandom", READ_FILE),
    ];

    #[repr(C)]
    #[derive(Default)]
    struct Ruleset {
        files: u64,
        network: u64,
        scoped: u64,
    }

    #[repr(C, packed)]
    struct Beneath {
        allowed: u64,
        parent: c_int,
    }

    /// Of a filter for system calls, as in `linux/filter.h`
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Step {
        code: u16,
        yes: u8,
        no: u8,
        value: u32,
    }

    #[repr(C)]
    struct Filter {
        len: u16,
        steps: *const Step,
    }

    pub struct Ready(Arc<Inner>);

    struct Inner {
        rules: Option<OwnedFd>,
        filter: Vec<Step>,
    }

    fn check(result: c_long) -> io::Result<c_long> {
        match result {
            -1 => Err(io::Error::last_os_error()),
            result => Ok(result),
        }
    }

    /// Which version of Landlock there is, or 0
    pub fn landlock() -> c_long {
        // SAFETY: With this flag, it only returns the version.
        let version = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<Ruleset>(),
                0usize,
                1 as c_uint,
            )
        };
        version.max(0)
    }

    fn has_seccomp() -> bool {
        let action: u32 = REFUSE;
        // SAFETY: It only reads the number, and says whether it knows it.
        let result = unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                2 as c_uint,
                0 as c_uint,
                &raw const action,
            )
        };
        result == 0 && ARCHITECTURE.is_some()
    }

    /// Add what is in a folder, or a file, to the rules. Those that can't be opened, as they aren't
    /// there, can't be reached later, either.
    fn allow(rules: &OwnedFd, path: &Path, access: u64) -> io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(libc::O_PATH);
        let Ok(file) = options.open(path) else {
            return Ok(());
        };
        let is_folder = file.metadata()?.is_dir();
        let access = if is_folder {
            access
        } else {
            access & FOR_FILES
        };
        add(rules.as_raw_fd(), file.as_raw_fd(), access)
    }

    fn add(rules: c_int, file: c_int, access: u64) -> io::Result<()> {
        let rule = Beneath {
            allowed: access,
            parent: file,
        };
        // SAFETY: Both are open, and it only reads the rule.
        let result = unsafe {
            libc::syscall(
                libc::SYS_landlock_add_rule,
                rules,
                1 as c_uint,
                &raw const rule,
                0 as c_uint,
            )
        };
        check(result).map(drop)
    }

    fn rules(plan: &Plan, version: c_long) -> io::Result<OwnedFd> {
        let mut known = FIRST;
        known |= if version >= 2 { REFER } else { 0 };
        known |= if version >= 3 { TRUNCATE } else { 0 };
        known |= if version >= 5 { DEVICE } else { 0 };
        let all = Ruleset {
            files: known,
            // TCP, both ways. The filter does the rest.
            network: if version >= 4 && !plan.has_network {
                3
            } else {
                0
            },
            // Signals, and sockets without a file
            scoped: if version >= 6 { 3 } else { 0 },
        };
        let size: usize = match version {
            ..4 => 8,
            4..6 => 16,
            _ => size_of::<Ruleset>(),
        };
        // SAFETY: It only reads as much as there is.
        let rules = check(unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &raw const all,
                size,
                0 as c_uint,
            )
        })?;
        // SAFETY: It is new, and nobody else has it.
        let rules = unsafe { OwnedFd::from_raw_fd(rules as c_int) };
        for path in SYSTEM {
            allow(&rules, Path::new(path), RUN & known)?;
        }
        for (path, access) in DEVICES {
            allow(&rules, Path::new(path), access & known)?;
        }
        allow(&rules, &plan.program, RUN & known)?;
        for path in &plan.read {
            allow(&rules, path, READ & known)?;
        }
        for path in &plan.write {
            allow(&rules, path, WRITE & known)?;
        }
        Ok(rules)
    }

    // -- The filter ----------------------------------------------------------------------

    const LOAD: u16 = 0x20;
    const IS: u16 = 0x15;
    const IS_AT_LEAST: u16 = 0x35;
    const HAS_BIT: u16 = 0x45;
    const RETURN: u16 = 0x06;

    const ALLOW: u32 = 0x7fff_0000;
    /// With the number of an error
    const REFUSE: u32 = 0x0005_0000;

    #[cfg(target_arch = "x86_64")]
    const ARCHITECTURE: Option<u32> = Some(0xc000_003e);
    #[cfg(target_arch = "aarch64")]
    const ARCHITECTURE: Option<u32> = Some(0xc000_00b7);
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCHITECTURE: Option<u32> = None;

    /// Those that look into other programs, change the system, or have the kernel do things that
    /// a filter doesn't see
    const REFUSED: [c_long; 37] = [
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_process_madvise,
        libc::SYS_pidfd_getfd,
        libc::SYS_kcmp,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_chroot,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_fsopen,
        libc::SYS_fsconfig,
        libc::SYS_fsmount,
        libc::SYS_fspick,
        libc::SYS_mount_setattr,
        libc::SYS_open_by_handle_at,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_kexec_load,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_acct,
        libc::SYS_syslog,
    ];

    /// All `CLONE_NEW…`, for namespaces
    const NAMESPACES: u32 = 0x7e02_0000;

    /// Which system calls are refused. `families` are the sockets that it can make.
    pub fn filter(families: &[c_int]) -> Vec<Step> {
        let step = |code, value, yes, no| Step {
            code,
            yes,
            no,
            value,
        };
        let load = |at| step(LOAD, at, 0, 0);
        let refuse = |error: c_int| step(RETURN, REFUSE | error as u32, 0, 0);
        let allow = step(RETURN, ALLOW, 0, 0);
        let is = |value: c_long, yes, no| step(IS, value as u32, yes, no);
        const NUMBER: u32 = 0;
        const MACHINE: u32 = 4;
        const FIRST: u32 = 16;
        const SECOND: u32 = 24;

        let mut steps = vec![
            load(MACHINE),
            step(IS, ARCHITECTURE.unwrap_or_default(), 1, 0),
            refuse(libc::EPERM),
            load(NUMBER),
        ];
        if cfg!(target_arch = "x86_64") {
            // The same with other numbers
            steps.extend([step(IS_AT_LEAST, 0x4000_0000, 0, 1), refuse(libc::EPERM)]);
        }
        for call in REFUSED {
            steps.extend([is(call, 0, 1), refuse(libc::EPERM)]);
        }
        // What it is for is somewhere in memory, where a filter can't look. The C library uses the
        // old one then.
        steps.extend([is(libc::SYS_clone3, 0, 1), refuse(libc::ENOSYS)]);
        steps.extend([
            is(libc::SYS_clone, 0, 4),
            load(FIRST),
            step(HAS_BIT, NAMESPACES, 0, 1),
            refuse(libc::EPERM),
            allow,
        ]);
        // These type into a terminal.
        steps.extend([
            is(libc::SYS_ioctl, 0, 5),
            load(SECOND),
            is(libc::TIOCSTI as c_long, 1, 0),
            is(libc::TIOCLINUX as c_long, 0, 1),
            refuse(libc::EPERM),
            allow,
        ]);
        let more = 2 + 2 * families.len() as u8;
        steps.extend([is(libc::SYS_socket, 0, more), load(FIRST)]);
        for family in families {
            steps.extend([is(c_long::from(*family), 0, 1), allow]);
        }
        steps.extend([refuse(libc::EACCES), allow]);
        steps
    }

    pub fn prepare(plan: &Plan, _is_on_mac: bool) -> Sandbox {
        let version = landlock();
        let rules = (version > 0).then(|| rules(plan, version));
        let rules = rules.and_then(|r| {
            r.inspect_err(|e| tracing::warn!("can't make rules for files: {e}"))
                .ok()
        });
        let families: &[c_int] = match plan.has_network {
            // The last one is for finding out which networks there are.
            true => &[libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK],
            false => &[],
        };
        let filter = match has_seccomp() {
            true => filter(families),
            false => Vec::new(),
        };
        let mut report = Report::default();
        // Before the third version, files could still be made empty.
        report.note(FILES, rules.is_some() && version >= 3);
        if !plan.has_network {
            report.note(NETWORK, !filter.is_empty());
        }
        // Since the sixth version, it can't end others either.
        report.note(
            PROGRAMS,
            !filter.is_empty() && rules.is_some() && version >= 6,
        );
        Sandbox {
            program: plan.program.clone(),
            arguments: Vec::new(),
            report,
            ready: Ready(Arc::new(Inner { rules, filter })),
        }
    }

    impl Ready {
        #[cfg(not(target_os = "wasi"))]
        pub fn apply(&self, command: &mut tokio::process::Command) {
            let inner = Arc::clone(&self.0);
            // SAFETY: It only makes system calls, with what is in memory already.
            unsafe { command.pre_exec(move || inner.enter()) };
        }
    }

    impl Inner {
        /// Runs in the new process, before the program does. If any of it fails, that doesn't start.
        fn enter(&self) -> io::Result<()> {
            let (yes, no) = (1 as c_ulong, 0 as c_ulong);
            // SAFETY: These have no requirements, but for memory that is there.
            unsafe {
                check(c_long::from(libc::prctl(
                    libc::PR_SET_NO_NEW_PRIVS,
                    yes,
                    no,
                    no,
                    no,
                )))?;
                if let Some(rules) = &self.rules {
                    // What it can know about itself. The folder is only there now.
                    let own = libc::open(c"/proc/self".as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
                    if own >= 0 {
                        let _ = add(rules.as_raw_fd(), own, READ);
                        libc::close(own);
                    }
                    check(libc::syscall(
                        libc::SYS_landlock_restrict_self,
                        rules.as_raw_fd(),
                        0 as c_uint,
                    ))?;
                }
                if !self.filter.is_empty() {
                    let filter = Filter {
                        len: self.filter.len() as u16,
                        steps: self.filter.as_ptr(),
                    };
                    check(libc::syscall(
                        libc::SYS_seccomp,
                        1 as c_uint,
                        0 as c_uint,
                        &raw const filter,
                    ))?;
                }
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// What the filter says to a system call
        fn run(steps: &[Step], machine: u32, number: c_long, arguments: [u64; 2]) -> u32 {
            let mut loaded = 0;
            let mut at = 0;
            loop {
                let step = steps[at];
                at += 1;
                let is_so = match step.code {
                    LOAD => {
                        loaded = match step.value {
                            0 => number as u32,
                            4 => machine,
                            16 => arguments[0] as u32,
                            24 => arguments[1] as u32,
                            other => panic!("{other}"),
                        };
                        continue;
                    }
                    RETURN => return step.value,
                    IS => loaded == step.value,
                    IS_AT_LEAST => loaded >= step.value,
                    HAS_BIT => loaded & step.value != 0,
                    other => panic!("{other}"),
                };
                at += usize::from(if is_so { step.yes } else { step.no });
            }
        }

        #[test]
        fn system_calls() {
            let Some(machine) = ARCHITECTURE else {
                return;
            };
            let refused = |error: c_int| REFUSE | error as u32;
            let (local, internet) = (libc::AF_UNIX as u64, libc::AF_INET as u64);
            for families in [&[][..], &[libc::AF_INET, libc::AF_INET6]] {
                let steps = filter(families);
                // A jump can't go further than that, and nothing goes past the end.
                assert!(steps.len() < 256);
                let call = |number, arguments| run(&steps, machine, number, arguments);
                assert_eq!(call(libc::SYS_read, [0, 0]), ALLOW);
                assert_eq!(call(libc::SYS_execve, [0, 0]), ALLOW);
                for number in REFUSED {
                    assert_eq!(call(number, [0, 0]), refused(libc::EPERM), "{number}");
                }
                assert_eq!(call(libc::SYS_clone3, [0, 0]), refused(libc::ENOSYS));
                let thread = libc::CLONE_VM | libc::CLONE_THREAD | libc::CLONE_SETTLS;
                assert_eq!(call(libc::SYS_clone, [thread as u64, 0]), ALLOW);
                for new in [libc::CLONE_NEWUSER, libc::CLONE_NEWNS, libc::CLONE_NEWNET] {
                    let flags = u64::from((new | libc::SIGCHLD) as u32);
                    assert_eq!(call(libc::SYS_clone, [flags, 0]), refused(libc::EPERM));
                }
                assert_eq!(call(libc::SYS_ioctl, [0, 0x5401]), ALLOW);
                for types in [libc::TIOCSTI, libc::TIOCLINUX] {
                    // The upper half doesn't count, for the kernel neither.
                    let arguments = [0, types as u64 | 1 << 32];
                    assert_eq!(call(libc::SYS_ioctl, arguments), refused(libc::EPERM));
                }
                assert_eq!(call(libc::SYS_socket, [local, 0]), refused(libc::EACCES));
                let expected = match families {
                    [] => refused(libc::EACCES),
                    _ => ALLOW,
                };
                assert_eq!(call(libc::SYS_socket, [internet, 0]), expected);
                let other = run(&steps, machine ^ 1, libc::SYS_read, [0, 0]);
                assert_eq!(other, refused(libc::EPERM));
                if cfg!(target_arch = "x86_64") {
                    let number = 0x4000_0000 | libc::SYS_socket;
                    assert_eq!(call(number, [internet, 0]), refused(libc::EPERM));
                }
            }
        }

        #[tokio::test]
        async fn a_shell_in_it() {
            let folder = std::env::temp_dir().join(format!("byo-sandbox-{}", std::process::id()));
            let (own, other) = (folder.join("own"), folder.join("other"));
            for path in [&own, &other] {
                std::fs::create_dir_all(path).unwrap();
            }
            std::fs::write(other.join("secret"), "secret").unwrap();
            let plan = Plan {
                program: "/bin/sh".into(),
                write: vec![own.clone()],
                ..Default::default()
            };
            let sandbox = Sandbox::new(&plan, false);
            let script = "echo mine > \"$1/a\"; mv \"$1/a\" \"$1/b\"; cat \"$1/b\";
                cat \"$2/secret\"; echo x > \"$2/new\"; cat /dev/null > \"$2/secret\"; ls /; (echo child);
                echo \"<$BYO_SOCKET>\"; true";
            let mut command = tokio::process::Command::new(&sandbox.program);
            command.args(["-c", script, "sh"]).arg(&own).arg(&other);
            command.env("BYO_SOCKET", "/x");
            sandbox.apply(&mut command);
            let output = command.output().await.unwrap();
            assert!(output.status.success(), "{output:?}");
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.starts_with("mine\n"), "{text}");
            assert!(text.contains("child\n") && text.contains("<>"), "{text}");
            // Whatever it says has to be true.
            if sandbox.report.keeps.contains(&FILES) {
                assert!(!text.contains("secret") && !text.contains("usr"), "{text}");
                assert!(!other.join("new").exists());
                let secret = std::fs::read_to_string(other.join("secret")).unwrap();
                assert_eq!(secret, "secret");
            } else {
                assert!(sandbox.report.lacks.contains(&FILES));
            }
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}

/// `sandbox-exec`, which still works, but has been called deprecated for years
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac {
    use super::*;

    const TOOL: &str = "/usr/bin/sandbox-exec";

    pub struct Ready;

    impl Ready {
        #[cfg(not(target_os = "wasi"))]
        pub fn apply(&self, _command: &mut tokio::process::Command) {}
    }

    /// The rules in its language, where the last one that fits counts
    pub fn rules(plan: &Plan, home: Option<&Path>, temporary: Option<&Path>) -> String {
        let quoted = |path: &Path| {
            // It only knows the real ones, such as `/private/tmp`.
            let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
            let text = path.to_string_lossy();
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        };
        let mut text = String::from("(version 1)\n(allow default)\n");
        // Nothing else has to be hidden from the system's own libraries, which look at a lot.
        for folder in home.into_iter().chain([Path::new("/Volumes")]) {
            text += &format!("(deny file-read-data (subpath {}))\n", quoted(folder));
        }
        text += "(deny file-write*)\n(allow file-write-data (literal \"/dev/null\"))\n";
        // Others would do something for it, or say what is in the clipboard.
        text += "(deny mach-lookup (global-name \"com.apple.pasteboard.1\")\n  \
                 (global-name \"com.apple.coreservices.launchservicesd\")\n  \
                 (global-name \"com.apple.tccd\") (global-name \"com.apple.windowserver.active\"))\n";
        text += "(deny appleevent-send)\n(deny signal (target others))\n";
        match plan.has_network {
            // This includes sockets that are files.
            true => text += "(deny network-outbound (remote unix-socket))\n",
            false => text += "(deny network*)\n",
        }
        text += &format!("(allow file-read* (literal {}))\n", quoted(&plan.program));
        for path in &plan.read {
            text += &format!("(allow file-read* (subpath {}))\n", quoted(path));
        }
        for path in plan.write.iter().map(PathBuf::as_path).chain(temporary) {
            let path = quoted(path);
            text += &format!("(allow file-read* file-write* (subpath {path}))\n");
        }
        text
    }

    #[cfg(target_os = "macos")]
    pub fn prepare(plan: &Plan, is_on_mac: bool) -> Sandbox {
        let is_there = is_on_mac && Path::new(TOOL).exists();
        let mut report = Report::default();
        report.note(FILES, is_there);
        if !plan.has_network {
            report.note(NETWORK, is_there);
        }
        // It can still look up most services of the system.
        report.note(PROGRAMS, false);
        let own = plan.program.to_string_lossy().into_owned();
        let (program, arguments) = match is_there {
            true => {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                // What it shares with the compositor is there.
                // SAFETY: This only returns a number.
                let user = unsafe { libc::geteuid() };
                let shared = std::env::temp_dir().join(format!("byo-shared-{user}"));
                let rules = rules(plan, home.as_deref(), Some(&shared));
                (TOOL.into(), vec!["-p".into(), rules, own])
            }
            false => (plan.program.clone(), Vec::new()),
        };
        Sandbox {
            program,
            arguments,
            report,
            ready: Ready,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_last_rule_counts() {
            let plan = Plan {
                program: "/no/byo-calculator".into(),
                read: vec!["/no/read".into()],
                write: vec!["/no/a \"b\"".into()],
                has_network: false,
            };
            let text = rules(&plan, Some(Path::new("/no")), None);
            let at = |part: &str| {
                text.find(part)
                    .unwrap_or_else(|| panic!("{part} in {text}"))
            };
            assert!(
                at("(deny file-read-data (subpath \"/no\"))")
                    < at("(allow file-read* (subpath \"/no/read\"))")
            );
            assert!(at("(deny file-write*)") < at("(subpath \"/no/a \\\"b\\\"\")"));
            assert!(text.contains("(deny network*)"));
            let plan = Plan {
                has_network: true,
                ..plan
            };
            assert!(!rules(&plan, None, None).contains("(deny network*)"));
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod none {
    use super::*;

    pub struct Ready;

    impl Ready {
        #[cfg(not(target_os = "wasi"))]
        pub fn apply(&self, _command: &mut tokio::process::Command) {}
    }

    pub fn prepare(plan: &Plan, _is_on_mac: bool) -> Sandbox {
        Sandbox {
            program: plan.program.clone(),
            arguments: Vec::new(),
            report: Report {
                keeps: Vec::new(),
                lacks: vec![FILES, NETWORK, PROGRAMS],
            },
            ready: Ready,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans() {
        let folder = std::env::temp_dir().join(format!("byo-plan-{}", std::process::id()));
        let own = folder.join("$NAME").to_str().unwrap().to_owned();
        let profile = Profile {
            read: vec!["/usr/share/x".into(), "relative".into()],
            write: vec![own],
        };
        let program = Path::new("/usr/bin/byo-calculator");
        let plan = profile.plan(program, false, false);
        assert_eq!(plan.read, [PathBuf::from("/usr/share/x")]);
        assert_eq!(plan.write, [folder.join("calculator")]);
        assert!(folder.join("calculator").is_dir());
        let plan = profile.plan(program, true, true);
        assert!(plan.write.len() > 1 && plan.has_network);
        // Where it was built
        std::fs::create_dir_all(folder.join("assets/nudge")).unwrap();
        std::fs::create_dir_all(folder.join("target/release")).unwrap();
        let built = folder.join("target/release/byo-solitaire");
        std::fs::write(&built, "").unwrap();
        if std::env::var_os("BYO_ASSETS").is_none() {
            let wanted = folder.canonicalize().unwrap().join("assets");
            assert_eq!(assets(&built), Some(wanted));
        }
        std::fs::remove_dir_all(folder).unwrap();
        if let Some(data) = data_folder() {
            let variable = "$DATA/byo-os/none-$NAME".to_owned();
            let profile = Profile {
                read: vec![variable, "$NOTHING/x".into()],
                ..Profile::default()
            };
            let plan = profile.plan(program, false, false);
            assert_eq!(plan.read, [data.join("byo-os/none-calculator")]);
        }
    }

    #[test]
    fn those_of_others() {
        for (program, has) in [
            ("/usr/bin/flatpak", true),
            ("/var/lib/flatpak/exports/bin/org.a.B", true),
            ("/usr/bin/byo-calculator", false),
        ] {
            assert_eq!(has_its_own(Path::new(program)), has, "{program}");
        }
    }

    #[test]
    fn reports() {
        let report = |keeps: &[&'static str], lacks: &[&'static str]| Report {
            keeps: keeps.to_vec(),
            lacks: lacks.to_vec(),
        };
        assert_eq!(report(&[FILES], &[]).state(), "on");
        assert_eq!(report(&[FILES], &[NETWORK]).state(), "partly");
        assert_eq!(report(&[], &[FILES]).state(), "none");
    }
}
