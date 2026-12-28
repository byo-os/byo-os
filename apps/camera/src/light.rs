//! The light next to the camera of a phone. On Linux, it is one of the LEDs in `/sys/class/leds`, if the system lets people of the
//! computer use it, as those for phones do.

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub struct Light {
    file: PathBuf,
    /// As bright as it gets. That is right for a short time, and most are made for it.
    most: u32,
}

impl Light {
    pub fn find() -> Option<Self> {
        Self::find_in(Path::new("/sys/class/leds"))
    }

    fn find_in(folder: &Path) -> Option<Self> {
        let entries = std::fs::read_dir(folder).ok()?.flatten();
        let names = entries.filter_map(|e| e.file_name().into_string().ok());
        // `white:torch` is made to stay on, and `white:flash` or `led:flash_0` often are, too.
        let is_light = |n: &String| n.contains("torch") || n.contains("flash");
        let mut names: Vec<String> = names.filter(is_light).collect();
        names.sort_by_key(|n| (!n.contains("torch"), n.clone()));
        names.iter().find_map(|name| {
            let folder = folder.join(name);
            let most = std::fs::read_to_string(folder.join("max_brightness")).ok()?;
            let light = Self {
                file: folder.join("brightness"),
                most: most.trim().parse().ok().filter(|m| *m > 0)?,
            };
            let file = std::fs::File::options().write(true).open(&light.file);
            file.is_ok().then_some(light)
        })
    }

    pub fn set(&self, is_on: bool) {
        let value = if is_on { self.most } else { 0 };
        if let Err(e) = std::fs::write(&self.file, value.to_string()) {
            tracing::warn!("can't change the light: {e}");
        }
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_that_can_stay_on() {
        let folder = std::env::temp_dir().join(format!("byo-camera-leds-{}", std::process::id()));
        for (name, most) in [
            ("input3::capslock", 1),
            ("white:flash", 100),
            ("white:torch", 60),
        ] {
            let led = folder.join(name);
            std::fs::create_dir_all(&led).unwrap();
            std::fs::write(led.join("max_brightness"), format!("{most}\n")).unwrap();
            std::fs::write(led.join("brightness"), "0").unwrap();
        }
        let light = Light::find_in(&folder).unwrap();
        let now = || std::fs::read_to_string(folder.join("white:torch/brightness")).unwrap();
        light.set(true);
        assert_eq!(now(), "60");
        drop(light);
        assert_eq!(now(), "0");
        assert_eq!(Light::find_in(&folder.join("nothing")), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
