//! Choosing a color, with a `ColorPicker`

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use byo_host_win32::dialogs::Answer;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::Result;

use super::panel::{Closed, Panel};
use super::texts;
use crate::ask::{color_of, color_text};
use crate::window::Window;
use crate::xaml::Xaml;

pub struct ColorPanel {
    pub panel: Panel,
    picker: ColorPicker,
    /// What the app has said last
    value: RefCell<Option<String>>,
    has_alpha: Cell<bool>,
}

impl ColorPanel {
    pub fn new(
        window: &Window,
        is_dark: bool,
        number: usize,
        props: &BTreeMap<String, String>,
    ) -> Result<Self> {
        let picker = ColorPicker::new()?;
        // The fields for the parts of a color are only there for those who want them, as most windows aren't high enough.
        picker.SetIsMoreButtonVisible(true)?;
        picker
            .framework()?
            .SetHorizontalAlignment(HorizontalAlignment::Center)?;
        let panel = Panel::new(window, is_dark, number, &picker.element()?)?;
        panel.dialog.SetPrimaryButtonText(&texts::ok())?;
        panel.dialog.SetCloseButtonText(&texts::cancel())?;
        panel
            .dialog
            .SetDefaultButton(ContentDialogButton::Primary)?;
        let new = Self {
            panel,
            picker,
            value: RefCell::default(),
            has_alpha: Cell::new(false),
        };
        new.set(props)?;
        Ok(new)
    }

    pub fn set(&self, props: &BTreeMap<String, String>) -> Result<()> {
        let props = Props(props);
        self.panel
            .set_title(props.get("title").unwrap_or_default())?;
        let has_alpha = props.has("alpha");
        self.has_alpha.set(has_alpha);
        self.picker.SetIsAlphaEnabled(has_alpha)?;
        // What someone has chosen stays until the app wants something else.
        let value = props.get("value").unwrap_or_default();
        if self.value.borrow().as_deref() == Some(value) {
            return Ok(());
        }
        self.value.replace(Some(value.to_owned()));
        let [r, g, b, a] = color_of(value).unwrap_or([0, 0, 0, 0xff]);
        let a = if has_alpha { a } else { 0xff };
        let color = Color { a, r, g, b };
        self.picker.SetPreviousColor(Some(color))?;
        self.picker.SetColor(color)
    }

    pub fn answer(&self) -> Result<Answer> {
        if self.panel.closed() != Closed::Primary {
            return Ok(Answer::Close);
        }
        let Color { a, r, g, b } = self.picker.Color()?;
        let value = color_text([r, g, b, a], self.has_alpha.get());
        Ok(Answer::Picked(vec![("value", value)]))
    }
}
