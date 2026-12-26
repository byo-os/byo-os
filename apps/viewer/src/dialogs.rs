//! What is in front of a window: questions, and the dialogs of others.

use std::path::PathBuf;

use byo_kit::out::{flag, val};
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
            Self::Ask(_) => ("app-window", format!("question{n}")),
            Self::SaveMarks(_) | Self::SaveCrop(_) => ("file-dialog", format!("save{n}")),
            Self::Print => ("print-dialog", format!("print{n}")),
            Self::Share => ("share", format!("share{n}")),
            Self::Crop => ("image-picker", format!("crop{n}")),
        }
    }
}

/// The name, label and variant of a button. The last one is what Enter does.
type Answer = (&'static str, &'static str, &'static str);

const CANCEL: Answer = ("cancel", "Cancel", "default");

impl Question {
    pub fn answers(&self) -> Vec<Answer> {
        match self {
            Self::Unsaved(_) => vec![
                ("discard", "Don’t save", "danger"),
                CANCEL,
                ("save", "Save", "primary"),
            ],
            Self::Crop(_) => vec![
                ("replace", "Replace it", "danger"),
                CANCEL,
                ("copy", "Save a copy…", "primary"),
            ],
            Self::Error(..) => vec![("cancel", "OK", "primary")],
        }
    }

    fn text(&self, name: &str) -> (String, String) {
        match self {
            Self::Unsaved(_) => (
                format!("Save what you have drawn on “{name}”?"),
                "It is lost otherwise.".into(),
            ),
            Self::Crop(_) => (
                format!("Replace “{name}”?"),
                "What isn’t on the cropped picture is gone then.".into(),
            ),
            Self::Error(title, why) => (title.clone(), why.clone()),
        }
    }

    pub fn draw(&self, n: u64, app: &str, name: &str, page: &mut Page) {
        let (title, note) = self.text(name);
        // About as many letters fit into a line.
        let lines = |text: &str, most: usize| text.chars().count().div_ceil(most).max(1);
        let height = 32 + 24 * lines(&title, 42) + 8 + 20 * lines(&note, 50) + 16 + 24;
        let props = [
            val("title", &*title),
            val("app-id", app),
            val("parent", format!("w{n}")),
            val("width", "400"),
            val("height", height.to_string()),
            flag("fixed"),
            flag("modal"),
            flag("sheet"),
        ];
        page.put_with("app-window", &format!("question{n}"), &props, |page| {
            let class =
                "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip";
            let body = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", &format!("questionbody{n}"), &body, |page| {
                let class = "text-base font-semibold text-fg w-full";
                page.text(&format!("questiontitle{n}"), &title, class);
                let class = "text-sm text-fg-muted w-full";
                page.text(&format!("questionnote{n}"), &note, class);
                page.view(&format!("questionspace{n}"), "flex-1", |_| ());
                let class = "w-full shrink-0 flex-row justify-end gap-2";
                page.view(&format!("questionrow{n}"), class, |page| {
                    for (answer, label, variant) in self.answers() {
                        let props = [val("label", label), val("variant", variant)];
                        page.put("button", &format!("answer{n}-{answer}"), &props);
                    }
                });
            });
        });
    }
}
