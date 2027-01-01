//! Questions, with what people can type or tick in them

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use byo_host_win32::dialogs::Answer;
use byo_host_win32::dialogs::alert::Alert;
use byo_winui_bindings::*;
use windows::Win32::UI::WindowsAndMessaging::IDCANCEL;
use windows_core::{EventRevoker, Interface, Result};

use super::panel::{Closed, Panel};
use crate::ask::{Places, places};
use crate::window::Window;
use crate::xaml::{OrSay, Xaml, text};

/// Between the text, the field and so on
const GAP: f64 = 12.0;

/// Which buttons only work with something in the field
#[derive(Default)]
struct Needs {
    primary: AtomicBool,
    secondary: AtomicBool,
}

pub struct Question {
    pub panel: Panel,
    shown: RefCell<Option<Alert>>,
    words: TextBlock,
    field: TextBox,
    password: PasswordBox,
    check: CheckBox,
    /// Buttons that have no place at the bottom
    more: StackPanel,
    needs: Arc<Needs>,
    pressed: RefCell<Vec<EventRevoker>>,
    _events: [EventRevoker; 3],
}

fn visible(element: &UIElement, is_visible: bool) -> Result<()> {
    element.ui()?.SetVisibility(match is_visible {
        true => Visibility::Visible,
        false => Visibility::Collapsed,
    })
}

/// Let people only press what works with what is in the field.
fn allow(dialog: &ContentDialog, needs: &Needs, is_empty: bool) -> Result<()> {
    let is_ready = |needs: &AtomicBool| !(is_empty && needs.load(Ordering::Relaxed));
    dialog.SetIsPrimaryButtonEnabled(is_ready(&needs.primary))?;
    dialog.SetIsSecondaryButtonEnabled(is_ready(&needs.secondary))
}

fn column() -> Result<StackPanel> {
    let column = StackPanel::new()?;
    column.SetSpacing(GAP)?;
    Ok(column)
}

fn places_of(alert: &Alert) -> Places {
    let is_cancel: Vec<bool> = alert.buttons.iter().map(|b| b.is_cancel).collect();
    places(&is_cancel)
}

impl Question {
    pub fn new(window: &Window, is_dark: bool, number: usize, alert: Alert) -> Result<Self> {
        let words = TextBlock::new()?;
        words.SetTextWrapping(TextWrapping::Wrap)?;
        let (field, password) = (TextBox::new()?, PasswordBox::new()?);
        let check = CheckBox::new()?;
        let (content, more) = (column()?, column()?);
        let children = content.children()?;
        for child in [
            words.element()?,
            field.element()?,
            password.element()?,
            check.element()?,
            more.element()?,
        ] {
            children.Append(&child)?;
        }
        // The field has the focus at first, or else the button for Enter, which the checkbox would take for itself.
        check.ui()?.SetIsTabStop(false)?;
        let panel = Panel::new(window, is_dark, number, &content.element()?)?;
        let needs = Arc::new(Needs::default());
        let changed = |is_empty: Result<bool>, dialog: &ContentDialog, needs: &Needs| {
            is_empty
                .and_then(|is_empty| allow(dialog, needs, is_empty))
                .or_say("follow what is typed in a question");
        };
        let events = [
            field.TextChanged({
                let (dialog, needs) = (panel.dialog.clone(), needs.clone());
                move |sender, _| {
                    if let Some(field) = sender.as_ref() {
                        let text = field.cast::<ITextBox>().and_then(|field| field.Text());
                        changed(text.map(|text| text.is_empty()), &dialog, &needs);
                    }
                }
            })?,
            password.PasswordChanged({
                let (dialog, needs) = (panel.dialog.clone(), needs.clone());
                move |sender, _| {
                    if let Some(field) = sender.as_ref() {
                        let text = field.cast::<IPasswordBox>();
                        let text = text.and_then(|field| field.Password());
                        changed(text.map(|text| text.is_empty()), &dialog, &needs);
                    }
                }
            })?,
            panel.dialog.Opened({
                let (field, password, check) = (field.clone(), password.clone(), check.clone());
                move |_, _| {
                    let ready = || {
                        field.SelectAll()?;
                        password.SelectAll()?;
                        check.ui()?.SetIsTabStop(true)
                    };
                    ready().or_say("prepare a question");
                }
            })?,
        ];
        let new = Self {
            panel,
            shown: RefCell::default(),
            words,
            field,
            password,
            check,
            more,
            needs,
            pressed: RefCell::default(),
            _events: events,
        };
        new.set(alert)?;
        Ok(new)
    }

    /// Show this from now on. What someone has typed stays, unless the app wants something else there.
    pub fn set(&self, alert: Alert) -> Result<()> {
        let old = self.shown.replace(Some(alert.clone()));
        let old = old.as_ref();
        if old == Some(&alert) {
            return Ok(());
        }
        self.panel.set_title(&alert.title)?;
        self.words.SetText(&alert.text)?;
        visible(&self.words.element()?, !alert.text.is_empty())?;
        self.set_field(&alert, old)?;
        visible(&self.check.element()?, alert.check.is_some())?;
        if let Some(check) = &alert.check {
            self.check
                .cast::<IContentControl>()?
                .SetContent(&text(check)?)?;
        }
        if old.is_none_or(|old| old.is_checked != alert.is_checked) {
            let check = self.check.cast::<IToggleButton>()?;
            check.SetIsChecked(Some(alert.is_checked))?;
        }
        self.set_buttons(&alert, old)
    }

    fn set_field(&self, alert: &Alert, old: Option<&Alert>) -> Result<()> {
        let field = alert.field.as_ref();
        let is_password = field.is_some_and(|field| field.is_password);
        visible(&self.field.element()?, field.is_some() && !is_password)?;
        visible(&self.password.element()?, is_password)?;
        let Some(field) = field else {
            return Ok(());
        };
        let known = old.and_then(|old| old.field.as_ref());
        let is_new_text =
            known.is_none_or(|k| k.text != field.text || k.is_password != field.is_password);
        // Nobody sees another name for it.
        let name = match field.placeholder.as_str() {
            "" => &alert.title,
            placeholder => placeholder,
        };
        if is_password {
            self.password.SetPlaceholderText(&field.placeholder)?;
            AutomationProperties::SetName(&self.password.element()?, name)?;
            if is_new_text {
                self.password.SetPassword(&field.text)?;
            }
        } else {
            self.field.SetPlaceholderText(&field.placeholder)?;
            AutomationProperties::SetName(&self.field.element()?, name)?;
            if is_new_text {
                self.field.SetText(&field.text)?;
            }
        }
        Ok(())
    }

    fn set_buttons(&self, alert: &Alert, old: Option<&Alert>) -> Result<()> {
        let places = places_of(alert);
        let button = |at: Option<usize>| at.and_then(|at| alert.buttons.get(at));
        let label = |at| button(at).map_or("", |button| button.label.as_str());
        let dialog = &self.panel.dialog;
        dialog.SetPrimaryButtonText(label(places.primary))?;
        dialog.SetSecondaryButtonText(label(places.secondary))?;
        dialog.SetCloseButtonText(label(places.close))?;
        let default = alert.default();
        let is_default = |at| default.is_some() && button(at) == default;
        dialog.SetDefaultButton(if is_default(places.primary) {
            ContentDialogButton::Primary
        } else if is_default(places.secondary) {
            ContentDialogButton::Secondary
        } else if is_default(places.close) {
            ContentDialogButton::Close
        } else {
            ContentDialogButton::None
        })?;
        let needs = |at| button(at).is_some_and(|button| alert.needs_text(button));
        let now = [needs(places.primary), needs(places.secondary)];
        self.needs.primary.store(now[0], Ordering::Relaxed);
        self.needs.secondary.store(now[1], Ordering::Relaxed);
        let typed = self.typed(alert)?;
        allow(
            dialog,
            &self.needs,
            typed.is_none_or(|typed| typed.is_empty()),
        )?;
        if old.is_some_and(|old| old.buttons == alert.buttons) {
            return Ok(());
        }
        let children = self.more.children()?;
        children.Clear()?;
        let mut pressed = Vec::new();
        for button in places.more.iter().filter_map(|at| alert.buttons.get(*at)) {
            let element = Button::new()?;
            element
                .cast::<IContentControl>()?
                .SetContent(&text(&button.label)?)?;
            element
                .framework()?
                .SetHorizontalAlignment(HorizontalAlignment::Stretch)?;
            let close = self.panel.closer(button.number);
            let base = element.cast::<IButtonBase>()?;
            pressed.push(base.Click(move |_, _| close())?);
            children.Append(&element.element()?)?;
        }
        visible(&self.more.element()?, !pressed.is_empty())?;
        self.pressed.replace(pressed);
        Ok(())
    }

    /// What is in the field, if there is one
    fn typed(&self, alert: &Alert) -> Result<Option<String>> {
        match &alert.field {
            None => Ok(None),
            Some(field) if field.is_password => self.password.Password().map(Some),
            Some(_) => self.field.Text().map(Some),
        }
    }

    pub fn answer(&self) -> Result<Answer> {
        let shown = self.shown.borrow();
        let Some(alert) = shown.as_ref() else {
            return Ok(Answer::Close);
        };
        let places = places_of(alert);
        let number = |at: Option<usize>| {
            let button = at.and_then(|at| alert.buttons.get(at));
            button.map_or(IDCANCEL.0, |button| button.number)
        };
        let number = match self.panel.closed() {
            Closed::Primary => number(places.primary),
            Closed::Secondary => number(places.secondary),
            Closed::Close => IDCANCEL.0,
            Closed::Other(number) => number,
        };
        let is_checked = self.check.cast::<IToggleButton>()?.IsChecked()?;
        Ok(alert.answer(number, self.typed(alert)?, is_checked))
    }
}
