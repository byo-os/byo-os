//! `stepper`: as `NumberBox` with its two buttons. The box of that can't be used here, as the engine has all keys and there is a unit
//! after the number.

use std::cell::Cell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Kind, Words, button, colors, tell};
use crate::values::Steps;
use crate::xaml::{Xaml, edges};

/// What a button that is held down waits before it goes on, and then between two steps, in milliseconds
const FIRST: i32 = 400;
const NEXT: i32 = 60;

const HEIGHT: f32 = 32.0;
const WIDE: f32 = 32.0;
/// Around the buttons, if they are in a field
const GAP: f32 = 4.0;
/// Before and after the text
const AROUND: f32 = 11.0;
const LEAST: f32 = 40.0;
const SIGN: f32 = 12.0;

/// The arrows, and what they are called as long as `NumberBox` hasn’t said it in the language of Windows, see [`super::Bench`]
const PARTS: [(&str, &str, bool); 2] = [
    ("\u{e70e}", "Increase", true),
    ("\u{e70d}", "Decrease", false),
];

#[derive(Clone)]
struct Now {
    node: NodeId,
    steps: Arc<Mutex<Steps>>,
}

impl Now {
    fn lock(&self) -> MutexGuard<'_, Steps> {
        self.steps.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn step(&self, is_up: bool) {
        let next = {
            let mut steps = self.lock();
            let next = steps.next(is_up);
            steps.value = next.unwrap_or(steps.value);
            next
        };
        if let Some(value) = next {
            let value = vec![("value".to_owned(), value.to_string())];
            tell(self.node, "change", value);
        }
    }
}

pub struct Stepper {
    grid: Grid,
    /// Only the look of a field. What is in it can't be changed there.
    field: TextBox,
    row: StackPanel,
    buttons: [RepeatButton; 2],
    now: Now,
    has_field: Cell<Option<bool>>,
    _clicks: [EventRevoker; 2],
}

/// Whether the buttons are in a field, which is another style for them
pub fn style(props: Props, env: &Env) -> String {
    match (props.get("text").is_some(), env.is_dark) {
        (false, _) => String::new(),
        (true, false) => "field".to_owned(),
        (true, true) => "field dark".to_owned(),
    }
}

impl Stepper {
    pub fn new(node: NodeId, style: &str, env: &Env) -> Result<Self> {
        let now = Now {
            node,
            steps: Arc::default(),
        };
        let field = super::text_frame::frame()?;
        let row = StackPanel::new()?;
        row.SetOrientation(Orientation::Horizontal)?;
        row.SetSpacing(f64::from(GAP))?;
        let framework = row.framework()?;
        framework.SetHorizontalAlignment(HorizontalAlignment::Right)?;
        let is_in_field = !style.is_empty();
        let make = |(sign, name, is_up): (&str, &str, bool)| {
            let button = RepeatButton::new()?;
            button.SetDelay(FIRST)?;
            button.SetInterval(NEXT)?;
            let element = button.element()?;
            if is_in_field {
                colors::recolor(
                    &element,
                    &colors::subtle("RepeatButton", env.is_dark, false),
                )?;
            }
            let framework = button.framework()?;
            framework.SetMinWidth(f64::from(WIDE))?;
            framework.SetMinHeight(0.0)?;
            framework.SetVerticalAlignment(VerticalAlignment::Stretch)?;
            button.control()?.SetPadding(edges([0.0; 4]))?;
            button
                .cast::<IContentControl>()?
                .SetContent(&button::symbol(sign, SIGN)?)?;
            AutomationProperties::SetName(&element, name)?;
            row.children()?.Append(&element)?;
            let now = now.clone();
            let click = button
                .cast::<IButtonBase>()?
                .Click(move |_, _| now.step(is_up))?;
            Ok::<_, windows_core::Error>((button, click))
        };
        let [(up, up_click), (down, down_click)] = [make(PARTS[0])?, make(PARTS[1])?];
        let grid = Grid::new()?;
        let children = grid.children()?;
        if is_in_field {
            children.Append(&field.element()?)?;
            framework.SetMargin(edges([f64::from(GAP); 4]))?;
        }
        children.Append(&row.element()?)?;
        Ok(Self {
            grid,
            field,
            row,
            buttons: [up, down],
            now,
            has_field: Cell::new(None),
            _clicks: [up_click, down_click],
        })
    }
}

impl Kind for Stepper {
    fn element(&self) -> Result<UIElement> {
        self.grid.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        self.buttons.iter().map(Xaml::element).collect()
    }

    fn focused(&self) -> Result<UIElement> {
        self.buttons[0].element()
    }

    /// The arrows have names of their own.
    fn named(&self) -> Result<UIElement> {
        match self.has_field.get() {
            Some(true) => self.field.element(),
            _ => self.row.element(),
        }
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        if let Some(names) = env.arrows.get() {
            for (button, name) in self.buttons.iter().zip(names) {
                AutomationProperties::SetName(&button.element()?, name)?;
            }
        }
        let text = props.get("text");
        self.has_field.set(Some(text.is_some()));
        self.field.SetText(text.unwrap_or_default())?;
        self.field.control()?.SetIsEnabled(!props.has("disabled"))?;
        let steps = Steps {
            value: props.number("value").unwrap_or(0.0),
            step: props.number("step").filter(|s| *s > 0.0).unwrap_or(1.0),
            min: props.number("min"),
            max: props.number("max"),
        };
        *self.now.lock() = steps;
        for (button, (_, _, is_up)) in self.buttons.iter().zip(PARTS) {
            let can = !props.has("disabled") && steps.next(is_up).is_some();
            button.control()?.SetIsEnabled(can)?;
        }
        Ok(())
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let buttons = 2.0 * WIDE + GAP;
        let width = match props.get("text") {
            Some(text) => words(text)[0].max(LEAST) + 2.0 * AROUND + buttons + GAP,
            None => buttons,
        };
        [width, HEIGHT]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
