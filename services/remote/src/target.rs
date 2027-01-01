//! The systems that the helper can be built for from here.

use byo_kit::{tr_later, tr_now};
/// One of those. All of it is from the list below, whatever the other computer calls itself.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// As in the names of our files
    pub system: &'static str,
    pub kind: &'static str,
    /// What Rust calls it
    pub triple: &'static str,
    /// For people
    pub name: &'static str,
}

/// Those for Linux need nothing of the system, not even a C library, so they run on all of them.
pub static ALL: [Target; 5] = [
    Target {
        system: "linux",
        kind: "x86_64",
        triple: "x86_64-unknown-linux-musl",
        name: tr_later!("Linux on x86-64"),
    },
    Target {
        system: "linux",
        kind: "aarch64",
        triple: "aarch64-unknown-linux-musl",
        name: tr_later!("Linux on 64-bit ARM"),
    },
    Target {
        system: "linux",
        kind: "armv7",
        triple: "armv7-unknown-linux-musleabihf",
        name: tr_later!("Linux on 32-bit ARM"),
    },
    Target {
        system: "macos",
        kind: "x86_64",
        triple: "x86_64-apple-darwin",
        name: tr_later!("macOS on Intel"),
    },
    Target {
        system: "macos",
        kind: "aarch64",
        triple: "aarch64-apple-darwin",
        name: tr_later!("macOS on Apple silicon"),
    },
];

impl Target {
    /// Its name for people
    pub fn shown(&self) -> &'static str {
        tr_now!(self.name)
    }
    /// From what `uname -sm` says there
    pub fn of(uname: &str) -> Option<&'static Self> {
        // The shell there may have said something before.
        uname.lines().rev().find_map(|line| {
            let mut words = line.split_whitespace();
            let system = match words.next()? {
                "Linux" => "linux",
                "Darwin" => "macos",
                _ => return None,
            };
            let kind = match words.next()? {
                "x86_64" | "amd64" => "x86_64",
                "aarch64" | "arm64" => "aarch64",
                // The second one is a newer processor that only runs 32-bit programs.
                "armv7l" | "armv8l" => "armv7",
                _ => return None,
            };
            Self::find(system, kind)
        })
    }

    fn find(system: &str, kind: &str) -> Option<&'static Self> {
        ALL.iter().find(|t| t.system == system && t.kind == kind)
    }

    /// Whether this computer is one
    pub fn is_here(&self) -> bool {
        let kind = match std::env::consts::ARCH {
            "arm" => "armv7",
            kind => kind,
        };
        self.system == std::env::consts::OS && self.kind == kind
    }

    /// The part of the names of variables for cargo
    pub fn variable(&self) -> String {
        self.triple.to_ascii_uppercase().replace('-', "_")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems() {
        let triple = |uname| Target::of(uname).map(|t| t.triple);
        let arm = Some("aarch64-unknown-linux-musl");
        assert_eq!(triple("Welcome\nLinux aarch64\n"), arm);
        assert_eq!(
            triple("Linux armv7l"),
            Some("armv7-unknown-linux-musleabihf")
        );
        assert_eq!(triple("Darwin arm64"), Some("aarch64-apple-darwin"));
        for other in [
            "",
            "FreeBSD amd64",
            "Linux riscv64",
            "Linux armv6l",
            "Linux",
        ] {
            assert_eq!(triple(other), None, "{other}");
        }
    }

    #[test]
    fn names_of_variables() {
        assert_eq!(ALL[0].variable(), "X86_64_UNKNOWN_LINUX_MUSL");
    }
}
