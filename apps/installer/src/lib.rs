//! Installs the system that someone tries from a disc or stick on this computer. `byo-installer` is the window, which has no special
//! rights, and `byo-install-system` does it, as root. See `INSTALLER.md`.

pub mod disks;
pub mod engine;
pub mod flavor;
pub mod layouts;
pub mod places;
pub mod plan;
pub mod window;

/// A file that is only there in a live system, see `distro/LIVE.md`
pub fn live_marker() -> &'static std::path::Path {
    std::path::Path::new("/run/byo-os/live")
}
