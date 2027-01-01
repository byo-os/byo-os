//! What the kernel says about devices that come and go, without udev

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// `add`, `remove` or `change`
    pub action: String,
    /// `drm` or `input`
    pub subsystem: String,
    /// In `/dev`, such as `input/event3`
    pub name: String,
}

pub struct Hotplug(OwnedFd);

impl Hotplug {
    pub fn new() -> io::Result<Self> {
        // SAFETY: A new socket, or -1. `address` is as large as is said.
        unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                libc::NETLINK_KOBJECT_UEVENT,
            );
            if fd == -1 {
                return Err(io::Error::last_os_error());
            }
            let socket = OwnedFd::from_raw_fd(fd);
            let mut address: libc::sockaddr_nl = std::mem::zeroed();
            address.nl_family = libc::AF_NETLINK as _;
            // What the kernel itself says. udev has another group.
            address.nl_groups = 1;
            let size = size_of_val(&address) as libc::socklen_t;
            if libc::bind(fd, (&raw const address).cast(), size) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(socket))
        }
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    /// What is about screens and input
    pub fn read(&self) -> Vec<Device> {
        let mut found = Vec::new();
        let mut bytes = [0_u8; 8192];
        loop {
            // SAFETY: Both are as large as is said.
            let (count, sender) = unsafe {
                let mut from: libc::sockaddr_nl = std::mem::zeroed();
                let mut size = size_of_val(&from) as libc::socklen_t;
                let count = libc::recvfrom(
                    self.fd(),
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                    0,
                    (&raw mut from).cast(),
                    &mut size,
                );
                (count, from.nl_pid)
            };
            if count <= 0 {
                return found;
            }
            // Other programs could send something, too.
            if sender == 0 {
                found.extend(parse(&bytes[..count as usize]));
            }
        }
    }
}

fn parse(message: &[u8]) -> Option<Device> {
    let mut device = Device::default();
    for line in message.split(|b| *b == 0) {
        let Some((key, value)) = std::str::from_utf8(line)
            .ok()
            .and_then(|l| l.split_once('='))
        else {
            continue;
        };
        match key {
            "ACTION" => device.action = value.to_owned(),
            "SUBSYSTEM" => device.subsystem = value.to_owned(),
            "DEVNAME" => device.name = value.to_owned(),
            _ => {}
        }
    }
    let is_ours = matches!(&*device.subsystem, "drm" | "input") && !device.name.is_empty();
    is_ours.then_some(device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_screens_and_input() {
        let message = b"change@/devices/pci0000:00/0000:00:02.0/drm/card0\0ACTION=change\0\
            DEVPATH=/devices/pci0000:00/0000:00:02.0/drm/card0\0SUBSYSTEM=drm\0HOTPLUG=1\0DEVNAME=dri/card0\0";
        let wanted = Device {
            action: "change".into(),
            subsystem: "drm".into(),
            name: "dri/card0".into(),
        };
        assert_eq!(parse(message), Some(wanted));
        assert_eq!(parse(b"ACTION=add\0SUBSYSTEM=net\0INTERFACE=eth0\0"), None);
        // What has the buttons, but no file
        assert_eq!(
            parse(b"ACTION=add\0SUBSYSTEM=input\0NAME=\"Mouse\"\0"),
            None
        );
        assert_eq!(parse(b"\xff\xfe"), None);
    }
}
