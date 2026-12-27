//! What is in front of a window: questions, and the dialogs of others.

use std::path::PathBuf;

use byo_kit::alert::Alert;
use byo_kit::page::Page;

/// What to do once nothing can be lost any more
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum After {
    Nothing,
    Close,
    /// Show another one of the files.
    Show(usize),
}

#[derive(Debug, PartialEq)]
pub enum Question {
    /// Whether to save the marks
    Unsaved(After),
    /// Where to put a picture that was cropped, which is in a file for now
    Crop(PathBuf),
    /// Something didn't work: a title, and why
    Error(String, String),
}

#[derive(Debug, PartialEq)]
pub enum Dialog {
    Ask(Question),
    /// Where to save the marks
    SaveMarks(After),
    /// Where to save a picture that was cropped
    SaveCrop(PathBuf),
    Print,
    Share,
    Crop,
}

impl Dialog {
    /// The type and ID of its object
    pub fn object(&self, n: u64) -> (&'static str, String) {
        match self {
            Self::Ask(_) => ("alert", format!("question{n}")),
            Self::SaveMarks(_) | Self::SaveCrop(_) => ("file-dialog", format!("save{n}")),
            Self::Print => ("print-dialog", format!("print{n}")),
            Self::Share => ("share", format!("share{n}")),
            Self::Crop => ("image-picker", format!("crop{n}")),
        }
    }
}

impl Question {
    fn alert(&self, name: &str) -> Alert {
        match self {
            Self::Unsaved(_) => Alert::new(&format!("Save what you have drawn on “{name}”?"))
                .text("It is lost otherwise.")
                .danger("discard", "Don’t save")
                .button("save", "Save")
                .cancel(),
            Self::Crop(_) => Alert::new(&format!("Replace “{name}”?"))
                .text("What isn’t on the cropped picture is gone then.")
                .danger("replace", "Replace it")
                .button("copy", "Save a copy…")
                .cancel(),
            Self::Error(title, why) => Alert::new(title).text(why).button("cancel", "OK"),
        }
    }

    pub fn draw(&self, n: u64, app: &str, name: &str, page: &mut Page) {
        let alert = self.alert(name).with("app-id", app);
        let alert = alert.parent(&format!("w{n}"));
        alert.put(&format!("question{n}"), page);
    }
}
