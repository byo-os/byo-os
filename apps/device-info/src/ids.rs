//! The tables `pci.ids` and `usb.ids`, which say who made a device and what it is called.

use std::collections::HashMap;
use std::path::Path;

#[derive(Default)]
pub struct Ids {
    /// Makers, and their devices
    names: HashMap<(u16, Option<u16>), String>,
    /// What devices are for, and more precisely
    classes: HashMap<(u8, Option<u8>), String>,
}

/// A number of some digits at the start of a line, and the name after it
fn entry(line: &str, digits: usize) -> Option<(u16, &str)> {
    let (number, name) = (line.get(..digits)?, line.get(digits..)?);
    let is_hex = number.bytes().all(|b| b.is_ascii_hexdigit());
    let name = name.strip_prefix("  ").filter(|_| is_hex)?;
    Some((u16::from_str_radix(number, 16).ok()?, name.trim()))
}

impl Ids {
    /// From the first of the files that is there
    pub fn read(files: &[&Path]) -> Self {
        // There are a few names that aren't in UTF-8.
        let mut found = files.iter().filter_map(|f| std::fs::read(f).ok());
        let text = found.next().unwrap_or_default();
        Self::parse(&String::from_utf8_lossy(&text))
    }

    pub fn parse(text: &str) -> Self {
        enum In {
            Maker(u16),
            Class(u8),
            Other,
        }
        let mut ids = Self::default();
        let mut inside = In::Other;
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') || line.starts_with("\t\t") {
                continue;
            }
            if let Some(line) = line.strip_prefix('\t') {
                match inside {
                    In::Maker(maker) => {
                        if let Some((id, name)) = entry(line, 4) {
                            ids.names.insert((maker, Some(id)), name.to_owned());
                        }
                    }
                    In::Class(class) => {
                        if let Some((id, name)) = entry(line, 2) {
                            ids.classes.insert((class, Some(id as u8)), name.to_owned());
                        }
                    }
                    In::Other => {}
                }
                continue;
            }
            // There are other tables at the end of the file for USB, which nobody needs here.
            inside = In::Other;
            if let Some((id, name)) = entry(line, 4) {
                ids.names.insert((id, None), name.to_owned());
                inside = In::Maker(id);
            } else if let Some((id, name)) = line.strip_prefix("C ").and_then(|l| entry(l, 2)) {
                ids.classes.insert((id as u8, None), name.to_owned());
                inside = In::Class(id as u8);
            }
        }
        ids
    }

    pub fn maker(&self, maker: u16) -> Option<String> {
        self.names.get(&(maker, None)).cloned()
    }

    pub fn device(&self, maker: u16, device: u16) -> Option<String> {
        self.names.get(&(maker, Some(device))).cloned()
    }

    /// The most precise name that there is
    pub fn class(&self, class: u8, sub: Option<u8>) -> Option<String> {
        let exact = self.classes.get(&(class, sub));
        exact.or_else(|| self.classes.get(&(class, None))).cloned()
    }
}

/// A number as the files of the kernel have it, with or without `0x`
pub fn hex(text: &str) -> Option<u32> {
    let text = text.trim();
    u32::from_str_radix(text.strip_prefix("0x").unwrap_or(text), 16).ok()
}
