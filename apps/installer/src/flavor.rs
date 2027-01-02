//! What is different between distributions, in a file that each of them has. So this program doesn't know any of them by name.

use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const FILE: &str = "byo-os/installer/flavor.toml";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Flavor {
    /// The squashfs that the live system runs from, which is copied
    #[serde(default)]
    pub image: PathBuf,
    /// Instead of copying the image, this program installs the system into the folder in `$TARGET`. It gets `user:password` as
    /// its input, and also does all that `finish` would.
    #[serde(default)]
    pub install: Option<PathBuf>,
    /// Runs in the new system, and makes it start: with an initramfs, a boot loader and so on
    #[serde(default)]
    pub finish: PathBuf,
    /// What whoever installs it is a member of, if these groups are there
    #[serde(default)]
    pub groups: Vec<String>,
    /// An address that has to answer before anything is changed, as the system is downloaded from there
    #[serde(default)]
    pub downloads_from: Option<String>,
}

pub fn read(text: &str) -> Result<Flavor, String> {
    let flavor: Flavor = toml::from_str(text).map_err(|e| e.to_string())?;
    let has_all =
        flavor.install.is_some() || (flavor.image.is_absolute() && flavor.finish.is_absolute());
    match has_all {
        true => Ok(flavor),
        false => Err("it needs an image and finish, or install".to_owned()),
    }
}

/// Next to our programs, in `share` for `bin`. What someone else has put somewhere doesn't count, as it runs as root.
pub fn find() -> Result<Flavor, String> {
    let program = std::env::current_exe().and_then(|p| p.canonicalize());
    let program = program.map_err(|e| e.to_string())?;
    let share = program.ancestors().nth(2).unwrap_or(Path::new("/usr"));
    let file = share.join("share").join(FILE);
    let text = std::fs::read_to_string(&file);
    let text = text.map_err(|e| format!("{}: {e}", file.display()))?;
    read(&text).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let all = "image = '/a'\nfinish = '/b'\ngroups = ['sudo']";
        assert_eq!(read(all).unwrap().groups, ["sudo"]);
        // The one of NixOS, as its name isn't checked anywhere else before a disc is made
        let nix = read(include_str!("../../../distro/nix/flavor.toml")).unwrap();
        assert!(byo_kit::web::host(&nix.downloads_from.unwrap()).is_some());
        assert!(read("image = '/a'").is_err());
        assert!(read("image = 'a'\nfinish = 'b'").is_err());
        assert!(read(&format!("{all}\nodd = 1")).is_err());
    }
}
