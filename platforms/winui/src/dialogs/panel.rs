//! What all `ContentDialog`s of ours have

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use byo_winui_bindings::*;
use windows_core::{EventRevoker, IInspectable, Interface, Result};

use crate::host::{Happened, host};
use crate::widgets::colors::{Colors, recolor};
use crate::widgets::resource;
use crate::window::Window;
use crate::xaml::{OrSay, Xaml, brush, text};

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
    colored: RefCell<Option<EventRevoker>>,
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
            colored: RefCell::new(None),
        })
    }

    pub fn set_title(&self, title: &str) -> Result<()> {
        match title {
            "" => self.dialog.SetTitle(None::<&IInspectable>),
            title => self.dialog.SetTitle(&text(title)?),
        }
    }

    /// Give its buttons, such as `PrimaryButton`, other colors. They only count before one sees them, but the buttons are only made once the
    /// dialog is in its window: otherwise, what is behind it would get white instead of dark.
    pub fn color(&self, buttons: Vec<(&'static str, Colors)>) -> Result<()> {
        let loading = self.dialog.framework()?.Loading(move |dialog, _| {
            let Some(control) = dialog.as_ref().and_then(|d| d.control().ok()) else {
                return;
            };
            for (name, colors) in &buttons {
                let color = || -> Result<()> {
                    control.ApplyTemplate()?;
                    let parts = control.cast::<IControlProtected>()?;
                    let button = parts.GetTemplateChild(*name)?.cast::<UIElement>()?;
                    recolor(&button, colors)?;
                    // It has those of its style already. The others only count once the pointer is there.
                    for (name, color) in colors {
                        match name.strip_prefix("Accent").unwrap_or(name) {
                            "ButtonForeground" => {
                                button.control()?.SetForeground(&brush(*color)?)?
                            }
                            "ButtonBackground" => {
                                button.control()?.SetBackground(&brush(*color)?)?
                            }
                            _ => {}
                        }
                    }
                    Ok(())
                };
                color().or_say("color a button of a dialog");
            }
        })?;
        self.colored.replace(Some(loading));
        Ok(())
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
