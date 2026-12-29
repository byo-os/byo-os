//! What reads files of others can't do anything else: no files, no networks, no other programs. On Linux, that is
//! seccomp and Landlock, on macOS `sandbox-exec`. Without them, nobody looks into files, and only names are known.
//!
//! The orchestrator does the same for apps, with other limits.

use std::io;
use std::path::Path;
use std::process::Command;

/// What is possible on this system
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Support {
    /// For our own worker
    pub worker: bool,
    /// For programs of others, such as `pdftotext`
    pub programs: bool,
}

/// How much memory it can have
const MEMORY: u64 = 512 << 20;
const MEMORY_OF_PROGRAMS: u64 = 1 << 30;
/// How much a program can write
const OUTPUT: u64 = 4 << 20;
/// Seconds of the processor
const SECONDS: u64 = 10;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
type Resource = libc::__rlimit_resource_t;
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
type Resource = libc::c_int;

/// `hard` can't be raised again.
fn limit(what: Resource, soft: u64, hard: u64) {
    let limit = libc::rlimit {
        rlim_cur: soft as libc::rlim_t,
        rlim_max: hard as libc::rlim_t,
    };
    // SAFETY: It only reads the structure. It may be refused, such as for memory on macOS.
    unsafe { libc::setrlimit(what, &raw const limit) };
}

/// Another [`SECONDS`] from now on, for the next file
pub fn allow_time() {
    // SAFETY: All zeros are valid, and it only writes there.
    let used = unsafe {
        let mut used: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &raw mut used);
        used.ru_utime.tv_sec + used.ru_stime.tv_sec
    };
    let soft = used.max(0) as u64 + SECONDS;
    // Only the first number, so that it can be raised again.
    limit(
        libc::RLIMIT_CPU as Resource,
        soft,
        libc::RLIM_INFINITY as u64,
    );
}

/// Called by the worker, before it gets anything. It can't be undone.
pub fn enter() -> io::Result<()> {
    limit(libc::RLIMIT_AS as Resource, MEMORY, MEMORY);
    limit(libc::RLIMIT_CORE as Resource, 0, 0);
    limit(libc::RLIMIT_FSIZE as Resource, 0, 0);
    system::enter()
}

pub fn support() -> Support {
    system::support()
}

/// A command for our own worker, which calls [`enter`] by itself
pub fn worker(program: &Path) -> Command {
    system::command(program, false)
}

/// A command for a program of others. It can only read what the system has, and what it gets as stdin.
pub fn program(program: &Path) -> io::Result<Command> {
    let mut command = system::command(program, true);
    // Only what all programs need, as others could be reached with some variables.
    command
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .env("PATH", "/usr/bin:/bin");
    command.current_dir("/");
    system::confine(&mut command, program)?;
    Ok(command)
}

/// Limits for the new process, before the program starts
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn limit_program() {
    limit(
        libc::RLIMIT_AS as Resource,
        MEMORY_OF_PROGRAMS,
        MEMORY_OF_PROGRAMS,
    );
    limit(libc::RLIMIT_CPU as Resource, SECONDS, SECONDS);
    limit(libc::RLIMIT_CORE as Resource, 0, 0);
    limit(libc::RLIMIT_FSIZE as Resource, OUTPUT, OUTPUT);
}

#[cfg(target_os = "linux")]
mod system {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    use std::os::unix::fs::OpenOptionsExt as _;
    use std::os::unix::process::CommandExt as _;

    use libc::{c_int, c_long, c_uint, c_ulong};

    use super::*;

    // As in `linux/landlock.h`
    const EXECUTE: u64 = 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const FIRST: u64 = (1 << 13) - 1;

    /// What a program needs to start, and fonts
    const PLACES: [&str; 13] = [
        "/usr",
        "/lib",
        "/lib32",
        "/lib64",
        "/bin",
        "/nix/store",
        "/gnu/store",
        "/run/current-system",
        "/etc/ld.so.cache",
        "/etc/fonts",
        "/etc/localtime",
        "/dev/urandom",
        "/dev/null",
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
    struct Step {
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

    fn check(result: c_long) -> io::Result<c_long> {
        match result {
            -1 => Err(io::Error::last_os_error()),
            result => Ok(result),
        }
    }

    /// Which version of Landlock there is, or 0
    fn landlock() -> c_long {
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

    const LOAD: u16 = 0x20;
    const IS: u16 = 0x15;
    const IS_AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    /// With the number of an error. Nothing is ever killed, as libraries begin to use new calls at any time.
    const REFUSE: u32 = 0x0005_0000;

    #[cfg(target_arch = "x86_64")]
    const ARCHITECTURE: Option<u32> = Some(0xc000_003e);
    #[cfg(target_arch = "aarch64")]
    const ARCHITECTURE: Option<u32> = Some(0xc000_00b7);
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCHITECTURE: Option<u32> = None;

    /// What neither may do: networks, other programs, and what a filter doesn't see
    const NEVER: [c_long; 28] = [
        libc::SYS_socket,
        libc::SYS_socketpair,
        libc::SYS_connect,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_pidfd_open,
        libc::SYS_pidfd_getfd,
        libc::SYS_kill,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_io_uring_setup,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_fsopen,
        libc::SYS_open_by_handle_at,
        libc::SYS_chroot,
        libc::SYS_pivot_root,
    ];

    /// What our worker doesn't need either, as it has all that it reads already
    const NOT_FOR_WORKER: [c_long; 16] = [
        libc::SYS_openat,
        libc::SYS_openat2,
        libc::SYS_execve,
        libc::SYS_execveat,
        libc::SYS_clone,
        libc::SYS_unlinkat,
        libc::SYS_renameat2,
        libc::SYS_linkat,
        libc::SYS_symlinkat,
        libc::SYS_mkdirat,
        libc::SYS_fchmod,
        libc::SYS_fchmodat,
        libc::SYS_fchownat,
        libc::SYS_ftruncate,
        libc::SYS_utimensat,
        libc::SYS_ioctl,
    ];

    /// The same with other numbers, on computers that had them before
    #[cfg(target_arch = "x86_64")]
    const OLD: [c_long; 10] = [
        libc::SYS_open,
        libc::SYS_creat,
        libc::SYS_fork,
        libc::SYS_vfork,
        libc::SYS_unlink,
        libc::SYS_rename,
        libc::SYS_mkdir,
        libc::SYS_rmdir,
        libc::SYS_chmod,
        libc::SYS_link,
    ];
    #[cfg(not(target_arch = "x86_64"))]
    const OLD: [c_long; 0] = [];

    fn filter(refused: impl Iterator<Item = c_long>) -> Vec<Step> {
        let step = |code, value, yes, no| Step {
            code,
            yes,
            no,
            value,
        };
        let refuse = |error: c_int| step(RETURN, REFUSE | error as u32, 0, 0);
        let mut steps = vec![
            // The kind of processor, whose numbers these are
            step(LOAD, 4, 0, 0),
            step(IS, ARCHITECTURE.unwrap_or_default(), 1, 0),
            refuse(libc::EPERM),
            step(LOAD, 0, 0, 0),
        ];
        if cfg!(target_arch = "x86_64") {
            steps.extend([step(IS_AT_LEAST, 0x4000_0000, 0, 1), refuse(libc::EPERM)]);
        }
        // The C library uses the old one then.
        steps.extend([
            step(IS, libc::SYS_clone3 as u32, 0, 1),
            refuse(libc::ENOSYS),
        ]);
        for call in refused {
            steps.extend([step(IS, call as u32, 0, 1), refuse(libc::EPERM)]);
        }
        steps.push(step(RETURN, ALLOW, 0, 0));
        steps
    }

    /// Only makes system calls, as it also runs between `fork` and `exec`.
    fn apply(rules: Option<&OwnedFd>, filter: &[Step]) -> io::Result<()> {
        let (yes, no) = (1 as c_ulong, 0 as c_ulong);
        let filter = Filter {
            len: filter.len() as u16,
            steps: filter.as_ptr(),
        };
        // SAFETY: These only read what is there.
        unsafe {
            check(c_long::from(libc::prctl(
                libc::PR_SET_NO_NEW_PRIVS,
                yes,
                no,
                no,
                no,
            )))?;
            if let Some(rules) = rules {
                check(libc::syscall(
                    libc::SYS_landlock_restrict_self,
                    rules.as_raw_fd(),
                    0 as c_uint,
                ))?;
            }
            check(libc::syscall(
                libc::SYS_seccomp,
                1 as c_uint,
                0 as c_uint,
                &raw const filter,
            ))?;
        }
        Ok(())
    }

    /// Everything about files, networks and signals that this version knows is refused, except for `places`.
    fn rules(version: c_long, places: &[&Path]) -> io::Result<OwnedFd> {
        let more = |least, bits: u64| if version >= least { bits } else { 0 };
        let all = Ruleset {
            files: FIRST | more(2, 1 << 13) | more(3, 1 << 14) | more(5, 1 << 15),
            network: more(4, 3),
            scoped: more(6, 3),
        };
        let size: usize = match version {
            ..4 => 8,
            4..6 => 16,
            _ => size_of::<Ruleset>(),
        };
        // SAFETY: It only reads as much as there is, and nobody else has the result.
        let rules = unsafe {
            let rules = check(libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &raw const all,
                size,
                0 as c_uint,
            ))?;
            OwnedFd::from_raw_fd(rules as c_int)
        };
        for place in places {
            let mut options = std::fs::OpenOptions::new();
            // What isn't there can't be reached later, either.
            let Ok(file) = options.read(true).custom_flags(libc::O_PATH).open(place) else {
                continue;
            };
            let is_folder = file.metadata()?.is_dir();
            let rule = Beneath {
                allowed: EXECUTE | READ_FILE | if is_folder { READ_DIR } else { 0 },
                parent: file.as_raw_fd(),
            };
            // SAFETY: Both are open, and it only reads the rule.
            check(unsafe {
                libc::syscall(
                    libc::SYS_landlock_add_rule,
                    rules.as_raw_fd(),
                    1 as c_uint,
                    &raw const rule,
                    0 as c_uint,
                )
            })?;
        }
        Ok(rules)
    }

    pub fn support() -> Support {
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
        let worker = result == 0 && ARCHITECTURE.is_some();
        Support {
            worker,
            programs: worker && landlock() > 0,
        }
    }

    pub fn enter() -> io::Result<()> {
        if ARCHITECTURE.is_none() {
            return Err(io::Error::other("no filter for this processor"));
        }
        let no = 0 as c_ulong;
        // Others can't look into it, as it has files that they may not have.
        // SAFETY: It has no requirements.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, no, no, no, no) };
        let rules = match landlock() {
            0 => None,
            version => Some(rules(version, &[])?),
        };
        apply(
            rules.as_ref(),
            &filter(NEVER.into_iter().chain(NOT_FOR_WORKER).chain(OLD)),
        )
    }

    pub fn command(program: &Path, _is_foreign: bool) -> Command {
        Command::new(program)
    }

    pub fn confine(command: &mut Command, program: &Path) -> io::Result<()> {
        if !support().programs {
            return Err(io::Error::other("no sandbox"));
        }
        let mut places: Vec<&Path> = PLACES.iter().map(Path::new).collect();
        places.push(program);
        let rules = rules(landlock(), &places)?;
        let filter = filter(NEVER.into_iter());
        // SAFETY: It only makes system calls, with what is in memory already.
        unsafe {
            command.pre_exec(move || {
                limit_program();
                apply(Some(&rules), &filter)
            });
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_filter() {
            let Some(machine) = ARCHITECTURE else {
                return;
            };
            let refused = [libc::SYS_socket, libc::SYS_execve];
            let steps = filter(refused.into_iter());
            let run = |machine: u32, number: c_long| {
                let (mut loaded, mut at) = (0, 0);
                loop {
                    let step = steps[at];
                    at += 1;
                    let is_so = match step.code {
                        LOAD => {
                            loaded = if step.value == 4 {
                                machine
                            } else {
                                number as u32
                            };
                            continue;
                        }
                        RETURN => return step.value,
                        IS => loaded == step.value,
                        IS_AT_LEAST => loaded >= step.value,
                        other => panic!("{other}"),
                    };
                    at += usize::from(if is_so { step.yes } else { step.no });
                }
            };
            assert_eq!(run(machine, libc::SYS_read), ALLOW);
            for call in refused {
                assert_eq!(run(machine, call), REFUSE | libc::EPERM as u32);
            }
            assert_eq!(run(machine, libc::SYS_clone3), REFUSE | libc::ENOSYS as u32);
            assert_eq!(
                run(machine ^ 1, libc::SYS_read),
                REFUSE | libc::EPERM as u32
            );
        }

        #[test]
        fn what_the_worker_may_do() {
            if !support().worker {
                eprintln!("skipped, as there is no seccomp here");
                return;
            }
            // Both are only for the thread that asks for them.
            let tried = std::thread::spawn(|| {
                enter().unwrap();
                [
                    std::fs::File::open("/etc/passwd").map(drop),
                    std::net::TcpListener::bind("127.0.0.1:0").map(drop),
                    Command::new("/bin/true").status().map(drop),
                ]
            });
            for result in tried.join().unwrap() {
                assert!(result.is_err());
            }
            assert!(std::fs::File::open("/etc/passwd").is_ok());
        }

        #[test]
        fn a_program_that_looks_around() {
            if !support().programs {
                eprintln!("skipped, as there is no Landlock here");
                return;
            }
            let folder = crate::db::tests::folder("confine");
            let secret = folder.join("secret");
            std::fs::write(&secret, "secret").unwrap();
            let mut command = super::super::program(Path::new("/bin/sh")).unwrap();
            let script = "echo here; cat \"$1\"; echo x > \"$1\"; ls \"$2\"; true";
            command.args(["-c", script, "sh"]).arg(&secret).arg(&folder);
            let output = command.output().unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "here\n",
                "{output:?}"
            );
            assert_eq!(std::fs::read(&secret).unwrap(), b"secret");
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::os::unix::process::CommandExt as _;

    use super::*;

    const TOOL: &str = "/usr/bin/sandbox-exec";

    pub fn support() -> Support {
        let is_there = Path::new(TOOL).exists();
        Support {
            worker: is_there,
            programs: is_there,
        }
    }

    /// It is confined from the start.
    pub fn enter() -> io::Result<()> {
        Ok(())
    }

    /// The last one that fits counts.
    fn rules(program: &Path, is_foreign: bool) -> String {
        let quoted = |path: &Path| {
            let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
            let text = path.to_string_lossy();
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        };
        let mut text =
            String::from("(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n");
        text += "(deny mach-lookup)\n(deny appleevent-send)\n(deny signal (target others))\n(deny process-fork)\n";
        let home = byo_kit::folders::home();
        for folder in [
            &*home,
            Path::new("/Volumes"),
            Path::new("/private/var/folders"),
        ] {
            text += &format!("(deny file-read-data (subpath {}))\n", quoted(folder));
        }
        let program = quoted(program);
        text += "(deny process-exec*)\n";
        text += &format!(
            "(allow process-exec* (literal {program}))\n(allow file-read* (literal {program}))\n"
        );
        if is_foreign {
            text += "(allow file-write-data (literal \"/dev/null\"))\n";
        }
        text
    }

    pub fn command(program: &Path, is_foreign: bool) -> Command {
        let mut command = Command::new(TOOL);
        command
            .arg("-p")
            .arg(rules(program, is_foreign))
            .arg(program);
        command
    }

    pub fn confine(command: &mut Command, _program: &Path) -> io::Result<()> {
        // SAFETY: It only makes system calls.
        unsafe {
            command.pre_exec(|| {
                limit_program();
                Ok(())
            });
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    use super::*;

    pub fn support() -> Support {
        Support::default()
    }

    pub fn enter() -> io::Result<()> {
        Err(io::Error::other("no sandbox"))
    }

    pub fn command(program: &Path, _is_foreign: bool) -> Command {
        Command::new(program)
    }

    pub fn confine(_: &mut Command, _: &Path) -> io::Result<()> {
        Err(io::Error::other("no sandbox"))
    }
}
