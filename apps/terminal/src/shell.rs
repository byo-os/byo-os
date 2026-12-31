//! A line-oriented shell for the private WASIX filesystem. No command
//! launches a host process. The terminal still owns tabs, keys and output.
pub use super::program::*;
pub use byo::pty::Size;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct Shell {
    line: String,
    cwd: PathBuf,
}

impl Shell {
    fn run(&mut self) -> io::Result<String> {
        let line = std::mem::take(&mut self.line);
        let (name, args) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let path = self.cwd.join(args);
        Ok(match name {
            "" => String::new(),
            "help" => "Built-ins: pwd, cd, ls, mkdir, cat, echo, clear, exit\r\n".into(),
            "pwd" => format!("{}\r\n", self.cwd.display()),
            "cd" => {
                if !path.is_dir() {
                    return Err(io::ErrorKind::NotADirectory.into());
                }
                self.cwd = path.canonicalize()?;
                String::new()
            }
            "ls" => {
                let mut files = std::fs::read_dir(path)?
                    .map(|e| e.map(|item| item.file_name().to_string_lossy().into_owned()))
                    .collect::<io::Result<Vec<_>>>()?;
                files.sort();
                format!("{}\r\n", files.join("  "))
            }
            "mkdir" => {
                std::fs::create_dir(path)?;
                String::new()
            }
            "cat" => {
                use io::Read;
                const MOST: usize = 65536;
                let mut data = Vec::new();
                std::fs::File::open(path)?
                    .take(MOST as u64 + 1)
                    .read_to_end(&mut data)?;
                let is_cut = data.len() > MOST;
                data.truncate(MOST);
                let text = String::from_utf8_lossy(&data);
                let note = if is_cut {
                    "\r\ncat: only the first 64 KB are shown"
                } else {
                    ""
                };
                format!("{text}{note}\r\n")
            }
            "echo" => format!("{args}\r\n"),
            "clear" => "\x1b[2J".into(),
            _ => format!("{name}: unavailable in the browser shell. Type help for commands.\r\n"),
        })
    }
}

pub struct Pty {
    shell: Mutex<Shell>,
    tell: Mutex<Box<dyn Fn(Output) -> bool + Send>>,
}

impl Pty {
    pub fn start(
        program: &Program,
        _: Size,
        tell: impl Fn(Output) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        if !program.command.is_empty() || program.there.is_some() || program.console.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "External commands need a BYO host.",
            ));
        }
        let cwd = program
            .folder
            .clone()
            .unwrap_or_else(|| Path::new("/workspace/home").into());
        tell(Output::Data(
            b"WASIX session shell. Type help for commands.\r\n$ ".to_vec(),
        ));
        Ok(Self {
            shell: Mutex::new(Shell {
                cwd,
                line: String::new(),
            }),
            tell: Mutex::new(Box::new(tell)),
        })
    }
    pub fn write(&self, data: impl Into<Vec<u8>>) {
        let mut shell = self.shell.lock().unwrap();
        let tell = self.tell.lock().unwrap();
        let mut text = String::new();
        // What is pasted can have both at the end of a line.
        let data = String::from_utf8_lossy(&data.into()).replace("\r\n", "\r");
        for c in data.chars() {
            match c {
                '\r' | '\n' if shell.line.trim() == "exit" => {
                    tell(Output::Ended(None));
                    return;
                }
                '\r' | '\n' => {
                    text.push_str("\r\n");
                    text.push_str(&shell.run().unwrap_or_else(|e| format!("{e}\r\n")));
                    text.push_str("$ ");
                }
                '\x03' => {
                    shell.line.clear();
                    text.push_str("^C\r\n$ ");
                }
                '\x7f' | '\x08' => {
                    if shell.line.pop().is_some() {
                        text.push('\x08');
                    }
                }
                _ if !c.is_control() && shell.line.len() < 4096 => {
                    shell.line.push(c);
                    text.push(c);
                }
                _ => {}
            }
        }
        tell(Output::Data(text.into_bytes()));
    }
    pub fn arrived(&self, _: usize) {}
    pub fn resize(&self, _: Size) {}
    pub fn busy_with(&self) -> Option<String> {
        None
    }
    pub fn folder(&self) -> Option<PathBuf> {
        Some(self.shell.lock().unwrap().cwd.clone())
    }
    pub fn is_secret(&self) -> bool {
        false
    }
}
