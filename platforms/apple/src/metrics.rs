//! sysinfo's Darwin network module needs RTM_IFINFO2, absent from the
//! iOS libc bindings. Keep its sandboxed system, CPU and disk backends,
//! and read the interface counters through the public getifaddrs API.
use std::{
    collections::HashMap,
    ffi::CStr,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr,
};
pub use sysinfo::*;

#[derive(Default)]
pub struct Networks(HashMap<String, Interface>);
#[derive(Default)]
pub struct Interface {
    addresses: Vec<Address>,
    received: u64,
    sent: u64,
}
pub struct Address {
    pub addr: IpAddr,
}
pub struct HiddenAddress;
impl HiddenAddress {
    pub fn is_unspecified(&self) -> bool {
        true
    }
}
impl std::fmt::Display for HiddenAddress {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Ok(())
    }
}
impl Interface {
    pub fn total_received(&self) -> u64 {
        self.received
    }
    pub fn total_transmitted(&self) -> u64 {
        self.sent
    }
    pub fn ip_networks(&self) -> &[Address] {
        &self.addresses
    }
    pub fn mac_address(&self) -> HiddenAddress {
        HiddenAddress
    }
}
impl Networks {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn new_with_refreshed_list() -> Self {
        let mut this = Self::default();
        this.refresh(true);
        this
    }
    pub fn list(&self) -> &HashMap<String, Interface> {
        &self.0
    }
    pub fn refresh(&mut self, _remove: bool) {
        let mut head = ptr::null_mut();
        // SAFETY: getifaddrs owns the linked list and its strings and
        // addresses until freeifaddrs. Only copied values leave this scope.
        unsafe {
            if libc::getifaddrs(&mut head) != 0 || head.is_null() {
                return;
            }
            self.0.clear();
            let mut cursor = head;
            while let Some(item) = cursor.as_ref() {
                cursor = item.ifa_next;
                if item.ifa_name.is_null() || item.ifa_addr.is_null() {
                    continue;
                }
                let name = CStr::from_ptr(item.ifa_name).to_string_lossy().into_owned();
                let iface = self.0.entry(name).or_default();
                let addr = item.ifa_addr;
                let family = (*addr).sa_family as i32;
                let len = (*addr).sa_len as usize;
                match family {
                    libc::AF_LINK if !item.ifa_data.is_null() => {
                        let stats = item.ifa_data.cast::<libc::if_data>().read_unaligned();
                        iface.received = u64::from(stats.ifi_ibytes);
                        iface.sent = u64::from(stats.ifi_obytes);
                    }
                    libc::AF_INET if len >= size_of::<libc::sockaddr_in>() => {
                        let bytes = addr
                            .cast::<libc::sockaddr_in>()
                            .read_unaligned()
                            .sin_addr
                            .s_addr
                            .to_ne_bytes();
                        iface.addresses.push(Address {
                            addr: IpAddr::V4(Ipv4Addr::from(bytes)),
                        });
                    }
                    libc::AF_INET6 if len >= size_of::<libc::sockaddr_in6>() => {
                        let bytes = addr
                            .cast::<libc::sockaddr_in6>()
                            .read_unaligned()
                            .sin6_addr
                            .s6_addr;
                        iface.addresses.push(Address {
                            addr: IpAddr::V6(Ipv6Addr::from(bytes)),
                        });
                    }
                    _ => {}
                }
            }
            libc::freeifaddrs(head);
        }
    }
}

use std::{
    ffi::{CString, OsStr, OsString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

// Simulator mounts can include unrelated host volumes. Use the app's
// documents directory as the only user-browsable root for its data volume.
#[derive(Default)]
pub struct Disks(Vec<Volume>);
pub struct Volume {
    root: PathBuf,
    stats: libc::statfs,
}
impl Disks {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn new_with_refreshed_list_specifics(kind: DiskRefreshKind) -> Self {
        let mut result = Self::new();
        result.refresh_specifics(true, kind);
        result
    }
    pub fn list(&self) -> &[Volume] {
        &self.0
    }
    pub fn refresh_specifics(&mut self, _remove: bool, _kind: DiskRefreshKind) {
        self.0.clear();
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let root = PathBuf::from(home).join("Documents");
        let Ok(path) = CString::new(root.as_os_str().as_bytes()) else {
            return;
        };
        let mut stats = std::mem::MaybeUninit::uninit();
        // SAFETY: statfs initializes the complete structure on success.
        if unsafe { libc::statfs(path.as_ptr(), stats.as_mut_ptr()) } == 0 {
            self.0.push(Volume {
                root,
                stats: unsafe { stats.assume_init() },
            });
        }
    }
}
impl Volume {
    pub fn mount_point(&self) -> &Path {
        &self.root
    }
    pub fn total_space(&self) -> u64 {
        self.stats
            .f_blocks
            .saturating_mul(u64::from(self.stats.f_bsize))
    }
    pub fn available_space(&self) -> u64 {
        self.stats
            .f_bavail
            .saturating_mul(u64::from(self.stats.f_bsize))
    }
    pub fn is_removable(&self) -> bool {
        false
    }
    pub fn is_read_only(&self) -> bool {
        self.stats.f_flags & libc::MNT_RDONLY as u32 != 0
    }
    pub fn name(&self) -> &OsStr {
        self.root.file_name().unwrap_or_default()
    }
    pub fn file_system(&self) -> &OsStr {
        // SAFETY: the kernel returns a null-terminated filesystem type.
        OsStr::from_bytes(unsafe { CStr::from_ptr(self.stats.f_fstypename.as_ptr()) }.to_bytes())
    }
    pub fn kind(&self) -> DiskKind {
        DiskKind::Unknown(-1)
    }
    pub fn usage(&self) -> DiskUsage {
        DiskUsage::default()
    }
}

// iOS has no system-wide process list. Sample only this process. No
// controller may send a signal to the host or its sibling controllers.
#[derive(Default)]
pub struct System {
    device: sysinfo::System,
    tasks: HashMap<Pid, Process>,
}
impl std::ops::Deref for System {
    type Target = sysinfo::System;
    fn deref(&self) -> &Self::Target {
        &self.device
    }
}
impl std::ops::DerefMut for System {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.device
    }
}
impl System {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn uptime() -> u64 {
        sysinfo::System::uptime()
    }
    pub fn host_name() -> Option<String> {
        sysinfo::System::host_name()
    }
    pub fn load_average() -> LoadAvg {
        sysinfo::System::load_average()
    }
    pub fn processes(&self) -> &HashMap<Pid, Process> {
        &self.tasks
    }
    pub fn process(&self, pid: Pid) -> Option<&Process> {
        self.tasks.get(&pid)
    }
    pub fn refresh_processes_specifics(
        &mut self,
        which: ProcessesToUpdate<'_>,
        _remove: bool,
        _kind: ProcessRefreshKind,
    ) -> usize {
        let pid = Pid::from_u32(std::process::id());
        if let ProcessesToUpdate::Some(ids) = which
            && !ids.contains(&pid)
        {
            return 0;
        }
        let now = Instant::now();
        let mut usage = std::mem::MaybeUninit::uninit();
        // SAFETY: getrusage initializes usage on success. RUSAGE_SELF
        // includes all the threads used by the embedded controllers.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
            return 0;
        }
        let usage = unsafe { usage.assume_init() };
        let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
        let time = seconds(usage.ru_utime) + seconds(usage.ru_stime);
        let cpu = self.tasks.get(&pid).map_or(0., |last| {
            (100. * (time - last.time).max(0.)
                / now.duration_since(last.at).as_secs_f64().max(1e-6)) as f32
        });
        let mut info = std::mem::MaybeUninit::<libc::mach_task_basic_info>::uninit();
        let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
        // SAFETY: task_info is restricted to the calling task. The flavor
        // and count match the storage supplied and are checked before use.
        let result = unsafe {
            libc::task_info(
                mach2::traps::mach_task_self(),
                libc::MACH_TASK_BASIC_INFO,
                info.as_mut_ptr().cast(),
                &mut count,
            )
        };
        let memory = if result == libc::KERN_SUCCESS && count == libc::MACH_TASK_BASIC_INFO_COUNT {
            unsafe { info.assume_init() }.resident_size
        } else {
            0
        };
        static FIRST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let started = *FIRST.get_or_init(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });
        self.tasks.insert(
            pid,
            Process {
                pid,
                cpu,
                memory,
                time,
                at: now,
                started,
                exe: std::env::current_exe().ok(),
                cwd: std::env::current_dir().ok(),
            },
        );
        1
    }
}
pub struct Process {
    pid: Pid,
    cpu: f32,
    memory: u64,
    time: f64,
    at: Instant,
    started: u64,
    exe: Option<PathBuf>,
    cwd: Option<PathBuf>,
}
impl Process {
    pub fn pid(&self) -> Pid {
        self.pid
    }
    pub fn parent(&self) -> Option<Pid> {
        None
    }
    pub fn name(&self) -> &OsStr {
        self.exe().and_then(Path::file_name).unwrap_or_default()
    }
    pub fn exe(&self) -> Option<&Path> {
        self.exe.as_deref()
    }
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
    pub fn cmd(&self) -> &[OsString] {
        &[]
    }
    pub fn thread_kind(&self) -> Option<ThreadKind> {
        None
    }
    pub fn user_id(&self) -> Option<&Uid> {
        None
    }
    pub fn effective_user_id(&self) -> Option<&Uid> {
        None
    }
    pub fn start_time(&self) -> u64 {
        self.started
    }
    pub fn cpu_usage(&self) -> f32 {
        self.cpu
    }
    pub fn memory(&self) -> u64 {
        self.memory
    }
    pub fn disk_usage(&self) -> DiskUsage {
        DiskUsage::default()
    }
    pub fn kill_with(&self, _signal: Signal) -> Option<bool> {
        None
    }
}
