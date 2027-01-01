//! What LocalSend 2 says, see <https://github.com/localsend/protocol>. Anyone in the network can say anything, so all of it
//! is checked here, before anything else sees it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::names::{is_possible, line};
use crate::outside::LARGEST;
use crate::send::{DEEPEST, LONGEST_TEXT};
use byo_kit::tr;

pub const PORT: u16 = 53317;
/// The group that everyone listens to
pub const GROUP: [u8; 4] = [224, 0, 0, 167];
pub const VERSION: &str = "2.0";
/// Where everything is
pub const BASE: &str = "/api/localsend/v2/";
/// Most files at once
pub const MOST_FILES: usize = 5000;
/// Bytes of the question about them
pub const LONGEST_WISH: usize = 4 << 20;
/// Bytes of what a device says about itself
pub const LONGEST_ABOUT: usize = 8 << 10;

/// What a device says about itself
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct About {
    pub alias: String,
    pub version: String,
    pub device_model: Option<String>,
    pub device_type: Option<String>,
    /// With HTTPS, this is the hash of its certificate.
    pub fingerprint: String,
    pub port: u16,
    pub protocol: String,
    pub download: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}

impl About {
    /// Read and clean it, or nothing if it can't be used
    pub fn read(data: &[u8]) -> Option<Self> {
        if data.len() > LONGEST_ABOUT {
            return None;
        }
        serde_json::from_slice::<Self>(data).ok()?.checked()
    }

    fn checked(self) -> Option<Self> {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let is_fine = self.version.starts_with("2.")
            && (1..=128).contains(&self.fingerprint.len())
            && self.fingerprint.chars().all(is_plain)
            && matches!(&*self.protocol, "" | "http" | "https");
        // Without a hash to compare, it wouldn't be said to whom the connection is.
        let is_hash =
            self.fingerprint.len() == 64 && self.fingerprint.chars().all(|c| c.is_ascii_hexdigit());
        if !is_fine || (self.is_encrypted() && !is_hash) {
            return None;
        }
        let name = line(&self.alias, 60).trim().to_owned();
        Some(Self {
            alias: if name.is_empty() {
                // Translators: Stands in for the name of a device
                tr!("Unknown").into()
            } else {
                name
            },
            device_model: None,
            device_type: self.device_type.filter(|t| t.len() < 20),
            ..self
        })
    }

    pub fn is_encrypted(&self) -> bool {
        self.protocol != "http"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Meta {
    pub id: String,
    pub file_name: String,
    pub size: u64,
    pub file_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

impl Meta {
    /// Folders are part of the name.
    pub fn path(&self) -> Vec<String> {
        self.file_name.split('/').map(str::to_owned).collect()
    }

    fn is_possible(&self) -> bool {
        let path = self.path();
        path.len() <= DEEPEST && path.iter().all(|p| is_possible(p)) && self.size <= LARGEST
    }

    /// A message is a small file whose preview is all of it.
    fn message(&self) -> Option<&str> {
        let preview = self.preview.as_deref()?;
        let is_all = preview.len() as u64 == self.size && preview.len() <= LONGEST_TEXT;
        (is_all && self.file_type.starts_with("text/")).then_some(preview)
    }
}

/// The question whether files are wanted
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub info: About,
    pub files: BTreeMap<String, Meta>,
}

impl Wish {
    pub fn read(data: &[u8]) -> Option<Self> {
        let wish: Self = serde_json::from_slice(data).ok()?;
        let is_fine =
            |(id, meta): (&String, &Meta)| (1..=200).contains(&id.len()) && meta.is_possible();
        if wish.files.is_empty() || wish.files.len() > MOST_FILES || !wish.files.iter().all(is_fine)
        {
            return None;
        }
        wish.bytes()?;
        // Some leave the protocol out here, and nobody connects to them because of this.
        let name = line(&wish.info.alias, 60).trim().to_owned();
        let info = About {
            alias: if name.is_empty() {
                tr!("Unknown").into()
            } else {
                name
            },
            ..About::default()
        };
        Some(Self { info, ..wish })
    }

    pub fn bytes(&self) -> Option<u64> {
        let mut sizes = self.files.values().map(|f| f.size);
        sizes
            .try_fold(0u64, u64::checked_add)
            .filter(|b| *b <= LARGEST)
    }

    pub fn message(&self) -> Option<&str> {
        let mut files = self.files.values();
        let only = files.next()?;
        files.next().is_none().then(|| only.message())?
    }

    /// What is at the top, as people see it
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for file in self.files.values() {
            let top = file.path().swap_remove(0);
            if !names.contains(&top) {
                names.push(top);
            }
            // Nobody reads more, and looking for them all would take long.
            if names.len() > 20 {
                break;
            }
        }
        names
    }
}

/// The answer: which files are wanted, and what to say with each
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Wanted {
    pub session_id: String,
    pub files: BTreeMap<String, String>,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn file(id: &str, name: &str, size: u64) -> Meta {
        Meta {
            id: id.into(),
            file_name: name.into(),
            size,
            file_type: "application/octet-stream".into(),
            ..Meta::default()
        }
    }

    pub fn wish(files: &[Meta]) -> Vec<u8> {
        let wish = Wish {
            info: About {
                alias: "Nice Orange".into(),
                ..About::default()
            },
            files: files.iter().map(|f| (f.id.clone(), f.clone())).collect(),
        };
        serde_json::to_vec(&wish).unwrap()
    }

    #[test]
    fn devices() {
        let hash = "aB".repeat(32);
        let text = |protocol: &str, print: &str| {
            format!(
                r#"{{"alias":"Nice\n Orange","version":"2.1","deviceModel":null,"deviceType":"mobile","fingerprint":"{print}",
                "port":53317,"protocol":"{protocol}","download":true,"announce":true,"more":1}}"#
            )
        };
        let about = About::read(text("https", &hash).as_bytes()).unwrap();
        assert_eq!(
            (&*about.alias, about.port, about.announce),
            ("Nice  Orange", 53317, Some(true))
        );
        assert!(about.is_encrypted());
        assert!(
            !About::read(text("http", "random").as_bytes())
                .unwrap()
                .is_encrypted()
        );
        for (protocol, print) in [
            ("https", "random"),
            ("ftp", &*hash),
            ("http", ""),
            ("http", "a b"),
        ] {
            assert!(
                About::read(text(protocol, print).as_bytes()).is_none(),
                "{protocol} {print}"
            );
        }
        assert!(About::read(&[b' '; LONGEST_ABOUT + 1]).is_none());
        assert!(About::read(b"{}").is_none() && About::read(b"[").is_none());
    }

    #[test]
    fn files() {
        let read = |files: &[Meta]| Wish::read(&wish(files));
        let some = read(&[
            file("1", "a/b.txt", 3),
            file("2", "a/c", 4),
            file("3", "d", 0),
        ])
        .unwrap();
        assert_eq!(
            (some.bytes(), some.names()),
            (Some(7), vec!["a".to_owned(), "d".into()])
        );
        assert_eq!(some.message(), None);
        for name in ["", "..", "../a", "/a", "a//b", "a/../b"] {
            assert!(read(&[file("1", name, 1)]).is_none(), "{name}");
        }
        assert!(read(&[]).is_none());
        assert!(read(&[file("1", "a", u64::MAX), file("2", "b", 1)]).is_none());
        let mut text = file("1", "x.txt", 5);
        text.file_type = "text/plain".into();
        text.preview = Some("hello".into());
        assert_eq!(read(&[text.clone()]).unwrap().message(), Some("hello"));
        // A preview that isn't all of it
        text.size = 6;
        assert_eq!(read(&[text]).unwrap().message(), None);
    }
}
