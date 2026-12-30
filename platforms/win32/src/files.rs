//! Match the portable host:files contract. A path alone never grants access.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use byo::{EventKind, Prop, ResponseKind};
use std::{io::Read, path::PathBuf};
use windows_sys::Win32::UI::Controls::Dialogs::*;

const LIMIT: usize = 8 * 1024 * 1024;
#[derive(Default)]
pub struct Files {
    opened: HashSet<String>,
    saves: HashSet<String>,
}

fn choose(owner: HWND, n: &Node) -> Result<(Vec<String>, String), &'static str> {
    let save = match prop(n, "mode") {
        "" | "open" => false,
        "save" => true,
        _ => return Err("unsupported"),
    };
    let mut data = vec![0u16; 65536];
    let title = wide(prop(n, "title"));
    let name = prop(n, "name");
    if save && !name.contains(['/', '\\', ':', '\0']) {
        let initial = wide(name);
        if initial.len() < data.len() {
            data[..initial.len()].copy_from_slice(&initial);
        }
    }
    let mut filters = Vec::new();
    let mut names = Vec::new();
    for line in prop(n, "filters").lines() {
        if let Some((label, patterns)) = line.split_once(':') {
            let patterns = patterns.split_whitespace().collect::<Vec<_>>().join(";");
            if patterns.is_empty() || label.is_empty() || line.contains('\0') {
                continue;
            }
            names.push(label);
            filters.extend(wide(label));
            filters.extend(wide(&patterns));
        }
    }
    filters.extend(wide("All files"));
    filters.extend(wide("*.*"));
    filters.push(0);
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrTitle: if title.len() > 1 {
            title.as_ptr()
        } else {
            null_mut()
        },
        lpstrFilter: filters.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: data.as_mut_ptr(),
        nMaxFile: data.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
                    | if yes(n, "multiple") {
                        OFN_ALLOWMULTISELECT
                    } else {
                        0
                    }
            },
        ..Default::default()
    };
    let result = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if result == 0 {
        return Err(if unsafe { CommDlgExtendedError() } == 0 {
            ""
        } else {
            "dialog"
        });
    }
    let mut fields = data
        .split(|c| *c == 0)
        .take_while(|s| !s.is_empty())
        .map(|s| String::from_utf16(s).map_err(|_| "invalid-name"));
    let first = fields.next().ok_or("invalid-name")??;
    let mut paths = Vec::new();
    for file in fields {
        paths.push(
            PathBuf::from(&first)
                .join(file?)
                .to_str()
                .ok_or("invalid-name")?
                .to_owned(),
        );
    }
    if paths.is_empty() {
        paths.push(first);
    }
    if paths.iter().any(|s| s.contains(['\r', '\n'])) {
        return Err("invalid-name");
    }
    Ok((
        paths,
        names
            .get(ofn.nFilterIndex.saturating_sub(1) as usize)
            .unwrap_or(&"")
            .to_string(),
    ))
}

impl Files {
    fn dialog(&mut self, owner: HWND, n: &Node) -> (EventKind, Vec<Prop>) {
        let grants = if prop(n, "mode") == "save" {
            &mut self.saves
        } else {
            &mut self.opened
        };
        match choose(owner, n) {
            Ok((paths, label)) if paths.len() + grants.len() <= 128 => {
                let mut props = vec![Prop::val("paths", paths.join("\n"))];
                if !label.is_empty() {
                    props.push(Prop::val("filter", label));
                }
                grants.extend(paths);
                (EventKind::from_wire("select"), props)
            }
            other => {
                let error = other.err().unwrap_or("too-many-files");
                (
                    EventKind::from_wire("close"),
                    if error.is_empty() {
                        vec![]
                    } else {
                        vec![Prop::val("error", error)]
                    },
                )
            }
        }
    }
    fn transfer(&mut self, method: &str, props: &[Prop]) -> Result<Vec<Prop>, &'static str> {
        let field = |name: &str| {
            props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == name => Some(value.as_ref()),
                _ => None,
            })
        };
        let path = field("path").ok_or("no-such-file")?;
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        match method {
            "read" if self.opened.contains(path) => {
                let file = std::fs::File::open(path).map_err(|_| "io")?;
                if !file.metadata().is_ok_and(|m| m.is_file()) {
                    return Err("io");
                }
                let mut bytes = Vec::new();
                file.take(LIMIT as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "io")?;
                if bytes.len() > LIMIT {
                    return Err("too-large");
                }
                let size = bytes.len().to_string();
                let content = if field("encoding") == Some("base64") {
                    Prop::val("base64", STANDARD.encode(bytes))
                } else {
                    Prop::val(
                        "text",
                        String::from_utf8(bytes).map_err(|_| "invalid-data")?,
                    )
                };
                Ok(vec![
                    content,
                    Prop::val("size", size),
                    Prop::val("name", name),
                ])
            }
            "write" if self.saves.remove(path) => {
                let bytes = match (field("text"), field("base64")) {
                    (Some(text), None) => text.as_bytes().to_owned(),
                    (None, Some(encoded)) => {
                        STANDARD.decode(encoded).map_err(|_| "invalid-data")?
                    }
                    _ => return Err("invalid-data"),
                };
                if bytes.len() > LIMIT {
                    return Err("too-large");
                }
                std::fs::write(path, bytes).map_err(|_| "io")?;
                Ok(vec![Prop::val("name", name)])
            }
            "release" => {
                self.opened.remove(path);
                self.saves.remove(path);
                Ok(vec![])
            }
            "read" | "write" => Err("denied"),
            _ => Err("unsupported"),
        }
    }
}

impl Host {
    pub(super) fn apply(
        &mut self,
        commands: Vec<Command>,
        update: &mut impl FnMut(Command) -> Vec<Command>,
    ) {
        let mut queue = std::collections::VecDeque::from([commands]);
        while let Some(commands) = queue.pop_front() {
            let changes = self.runtime.apply(&commands);
            self.render();
            for id in changes.changed {
                let Some(n) = self
                    .runtime
                    .tree()
                    .get(&id)
                    .filter(|n| kind(n) == "file-dialog")
                else {
                    continue;
                };
                let owner = self
                    .windows
                    .get(prop(n, "parent"))
                    .copied()
                    .unwrap_or_default();
                let (event, props) = self.files.dialog(owner, n);
                if let Some(reply) = self.runtime.event(&id, event, props) {
                    queue.push_back(update(reply));
                }
            }
            for command in commands {
                if let Command::Request {
                    seq,
                    kind,
                    targets,
                    props,
                } = command
                    && matches!(&targets[..],[target] if target=="host:files")
                {
                    let props = self
                        .files
                        .transfer(kind.as_str(), &props)
                        .unwrap_or_else(|e| vec![Prop::val("error", e)]);
                    queue.push_back(update(Command::Response {
                        kind: ResponseKind::from_wire(kind.as_str()),
                        seq,
                        props,
                        body: None,
                    }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_transfers() {
        let mut files = Files::default();
        let file = std::env::temp_dir().join(format!("byo-test-{}.txt", std::process::id()));
        let path = file.to_str().unwrap();
        assert!(!file.exists());
        let props = [Prop::val("path", path), Prop::val("text", "Coast 水")];
        assert!(files.transfer("write", &props).is_err());
        files.saves.insert(path.into());
        files.transfer("write", &props).unwrap();
        assert!(files.transfer("write", &props).is_err());
        assert!(files.transfer("read", &props).is_err());
        files.opened.insert(path.into());
        assert_eq!(files.transfer("read", &props).unwrap()[0], props[1]);
        files.transfer("release", &props).unwrap();
        assert!(files.transfer("read", &props).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
