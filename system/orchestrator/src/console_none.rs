//! There are no consoles where there are no terminals like those of Unix. This is what
//! `console.rs` has otherwise.

use std::io;

use byo::Prop;
use tokio::sync::mpsc::Sender;

use crate::process::ProcessId;

#[cfg(windows)]
pub type Terminal = std::os::windows::io::OwnedHandle;

#[derive(Debug)]
pub enum News {}

pub type Told = (ProcessId, News);

pub enum Console {}

impl Console {
    pub fn open(_is_read_only: bool) -> io::Result<(Self, Terminal)> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn run(&mut self, _id: ProcessId, _group: Option<u32>, _tell: Sender<Told>) {}

    pub fn add(&mut self, _news: News) {}

    pub fn end(&mut self, _how: String) {}

    pub fn wait_for_rest(&self, _id: ProcessId, _tell: Sender<Told>) {}

    pub fn trace(&mut self, _id: ProcessId, _tell: Sender<Told>) {}

    pub fn wait(&mut self, _seq: u64, _from: u64) {}

    pub fn answers(&mut self) -> Vec<(u64, Vec<Prop>)> {
        Vec::new()
    }

    pub fn type_in(&mut self, _data: Vec<u8>) {}

    pub fn resize(&self, _cols: u16, _rows: u16) {}
}
