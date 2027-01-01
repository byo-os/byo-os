//! What all `ContentDialog`s of ours have

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use byo_winui_bindings::*;
use windows_core::{EventRevoker, IInspectable, Interface, Result};

use crate::host::{Happened, host};
use crate::widgets::resource;
use crate::window::Window;
use crate::xaml::{OrSay, Xaml, text};

/// How someone has closed one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    Primary,
    Secondary,
    /// With the last button, with Escape, or by us
    Close,
    /// With a button of ours
    Other(i32),
}

const PRIMARY: i32 = -1;
const SECONDARY: i32 = -2;

pub struct Panel {
    pub dialog: ContentDialog,
    /// How it was closed: one of ours has a positive number.
    how: Arc<AtomicI32>,
    _closed: EventRevoker,
}

impl Panel {
    /// `number` is what the host hears once it is closed.
    pub fn new(window: &Window, is_dark: bool, number: usize, content: &UIElement) -> Result<Self> {
        let dialog = ContentDialog::new()?;
        // Those that are made in code would have that of Windows 10.
        let style = resource::<Style>("DefaultContentDialogStyle");
        if let Some(style) = style.or_say("find the style of dialogs") {
            dialog.framework()?.SetStyle(&style)?;
        }
        dialog.ui()?.SetXamlRoot(&window.xaml_root()?)?;
        // It isn't in our content, so it doesn't get this from there.
        dialog.framework()?.SetRequestedTheme(match is_dark {
            true => ElementTheme::Dark,
            false => ElementTheme::Light,
        })?;
        dialog.cast::<IContentControl>()?.SetContent(content)?;
        let how = Arc::new(AtomicI32::new(0));
        let closed = dialog.Closed({
            let how = how.clone();
            move |_, args| {
                let args = args
                    .as_ref()
                    .and_then(|args| args.cast::<IContentDialogClosedEventArgs>().ok());
                match args.and_then(|args| args.Result().ok()) {
                    Some(ContentDialogResult::Primary) => how.store(PRIMARY, Ordering::Relaxed),
                    Some(ContentDialogResult::Secondary) => how.store(SECONDARY, Ordering::Relaxed),
                    _ => {}
                }
                if let Some(host) = host() {
                    host.happened(Happened::DialogDone(number));
                }
            }
        })?;
        Ok(Self {
            dialog,
            how,
            _closed: closed,
        })
    }

    pub fn set_title(&self, title: &str) -> Result<()> {
        match title {
            "" => self.dialog.SetTitle(None::<&IInspectable>),
            title => self.dialog.SetTitle(&text(title)?),
        }
    }

    /// One of its buttons, such as `PrimaryButton`. Colors only count for it before it is shown.
    pub fn button(&self, name: &str) -> Result<UIElement> {
        let control = self.dialog.control()?;
        control.ApplyTemplate()?;
        let part = control.cast::<IControlProtected>()?;
        part.GetTemplateChild(name)?.cast()
    }

    pub fn show(&self) -> Result<()> {
        // `Closed` says the rest.
        self.dialog.ShowAsync().map(|_| ())
    }

    pub fn hide(&self) {
        self.dialog.Hide().or_say("close a dialog");
    }

    /// Has a button of ours close it. The function can go to where it is pressed.
    pub fn closer(&self, number: i32) -> impl Fn() + Send + Sync + 'static {
        let (dialog, how) = (self.dialog.clone(), self.how.clone());
        move || {
            how.store(number, Ordering::Relaxed);
            dialog.Hide().or_say("close a dialog");
        }
    }

    pub fn closed(&self) -> Closed {
        match self.how.load(Ordering::Relaxed) {
            PRIMARY => Closed::Primary,
            SECONDARY => Closed::Secondary,
            0 => Closed::Close,
            number => Closed::Other(number),
        }
    }
}
