//! `slider` and `progress-bar`, with a line of text above them

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Kind, Words, tell};
use crate::host::host;
use crate::values::{Drag, between_ticks};
use crate::xaml::{Xaml, hear_pointer};

const WIDTH: f32 = 160.0;
const SLIDER: f32 = 32.0;
/// The bar itself, and what is between it and the text
const BAR: f32 = 4.0;
const GAP: f32 = 4.0;

/// One text at the start, and one at the end
struct Line {
    grid: Grid,
    texts: [TextBlock; 2],
}

pub fn column(kind: GridUnitType) -> Result<ColumnDefinition> {
    let column = ColumnDefinition::new()?;
    column.SetWidth(GridLength {
        value: 1.0,
        grid_unit_type: kind,
    })?;
    Ok(column)
}

pub fn words() -> Result<TextBlock> {
    let words = TextBlock::new()?;
    words.SetTextTrimming(TextTrimming::CharacterEllipsis)?;
    words
        .framework()?
        .SetVerticalAlignment(VerticalAlignment::Center)?;
    Ok(words)
}

impl Line {
    fn new() -> Result<Self> {
        let grid = Grid::new()?;
        grid.SetColumnSpacing(8.0)?;
        let columns = grid.ColumnDefinitions()?;
        columns.Append(&column(GridUnitType::Star)?)?;
        columns.Append(&column(GridUnitType::Auto)?)?;
        let texts = [words()?, words()?];
        for (i, text) in texts.iter().enumerate() {
            Grid::SetColumn(&text.cast::<FrameworkElement>()?, i as i32)?;
            grid.children()?.Append(&text.element()?)?;
        }
        Ok(Self { grid, texts })
    }

    fn set(&self, texts: [&str; 2]) -> Result<()> {
        for (shown, text) in self.texts.iter().zip(texts) {
            shown.SetText(text)?;
        }
        let is_shown = texts.iter().any(|text| !text.is_empty());
        self.grid.ui()?.SetVisibility(match is_shown {
            true => Visibility::Visible,
            false => Visibility::Collapsed,
        })
    }
}

/// How high a line with these is
fn above(texts: [&str; 2], words: Words) -> f32 {
    let heights = texts.map(|text| words(text)[1]);
    heights[0].max(heights[1])
}

/// Both of them, one below the other
fn below(line: &Line, control: &UIElement) -> Result<StackPanel> {
    let stack = StackPanel::new()?;
    let children = stack.children()?;
    children.Append(&line.grid.element()?)?;
    children.Append(control)?;
    Ok(stack)
}

/// The value, which the control and those who listen to it share
#[derive(Clone)]
struct Value {
    node: NodeId,
    now: Arc<Mutex<Drag>>,
}

impl Value {
    /// It is never locked while XAML is called, as that may call back.
    fn lock(&self) -> MutexGuard<'_, Drag> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, event: &str, value: f64) {
        let value = vec![("value".to_owned(), value.to_string())];
        tell(self.node, event, value);
    }

    fn moved(&self, value: f64) {
        if !self.lock().moved(value) {
            return;
        }
        self.tell("input", value);
        // It can move before we hear that it is held, and a screen reader never holds it.
        if let Some(host) = host() {
            let this = self.clone();
            host.later(move || this.settle());
        }
    }

    fn settle(&self) {
        let value = self.lock().settle();
        if let Some(value) = value {
            self.tell("change", value);
        }
    }
}

pub struct Slide {
    stack: StackPanel,
    line: Line,
    slider: Slider,
    value: Value,
    _changed: EventRevoker,
}

/// Without steps, it still goes in steps of this part of all.
const FINE: f64 = 1000.0;

impl Slide {
    pub fn new(node: NodeId) -> Result<Self> {
        let slider = Slider::new()?;
        let line = Line::new()?;
        let stack = below(&line, &slider.element()?)?;
        let value = Value {
            node,
            now: Arc::default(),
        };
        let changed = slider.cast::<IRangeBase>()?.ValueChanged({
            let value = value.clone();
            move |sender, _| {
                let range = sender.as_ref().and_then(|s| s.cast::<IRangeBase>().ok());
                if let Some(Ok(now)) = range.map(|range| range.Value()) {
                    value.moved(now);
                }
            }
        })?;
        let ui = slider.ui()?;
        let held = value.clone();
        hear_pointer(&ui, &UIElement::PointerPressedEvent()?, move |_, _| {
            held.lock().hold();
        })?;
        for event in [
            UIElement::PointerReleasedEvent()?,
            UIElement::PointerCaptureLostEvent()?,
            UIElement::PointerCanceledEvent()?,
        ] {
            let value = value.clone();
            hear_pointer(&ui, &event, move |_, _| {
                value.lock().release();
                value.settle();
            })?;
        }
        Ok(Self {
            stack,
            line,
            slider,
            value,
            _changed: changed,
        })
    }
}

impl Slide {
    fn limit(&self, props: Props, [min, value, max]: [f64; 3]) -> Result<()> {
        let range = self.slider.cast::<IRangeBase>()?;
        let fine = ((max - min) / FINE).max(f64::EPSILON);
        self.slider
            .SetStepFrequency(step_of(props).unwrap_or(fine))?;
        range.SetMinimum(min)?;
        range.SetMaximum(max)?;
        range.SetValue(value)
    }
}

fn step_of(props: Props) -> Option<f64> {
    props.number("step").filter(|step| *step > 0.0)
}

fn slider_texts(props: Props<'_>) -> [&str; 2] {
    [props.label(), props.get("text").unwrap_or_default()]
}

impl Kind for Slide {
    fn element(&self) -> Result<UIElement> {
        self.stack.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.slider.element()?])
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        self.line.set(slider_texts(props))?;
        let (min, max) = props.range();
        let value = props.number("value").unwrap_or(min).clamp(min, max);
        let range = self.slider.cast::<IRangeBase>()?;
        if self.value.lock().begin() {
            // It changes its value by itself if that doesn't fit its limits or steps.
            let done = self.limit(props, [min, value, max]);
            let shown = range.Value();
            self.value.lock().set(shown.unwrap_or(value));
            done?;
        }
        let step = step_of(props);
        // The value is above it already, and a part of a whole number would only be 0 there.
        let has_hint = props.get("text").is_none() && step.is_some_and(|step| step >= 1.0);
        self.slider.SetIsThumbToolTipEnabled(has_hint)?;
        let ticks = between_ticks(min, max, props.number("ticks").unwrap_or(0.0));
        self.slider.SetTickFrequency(ticks.unwrap_or(0.0))?;
        self.slider.SetTickPlacement(match ticks {
            Some(_) => TickPlacement::Outside,
            None => TickPlacement::None,
        })
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        [WIDTH, above(slider_texts(props), words) + SLIDER]
    }

    /// It takes all the space that there is.
    fn is_measured(&self) -> bool {
        false
    }
}

pub struct Progress {
    stack: StackPanel,
    line: Line,
    bar: ProgressBar,
}

impl Progress {
    pub fn new() -> Result<Self> {
        let bar = ProgressBar::new()?;
        let range = bar.cast::<IRangeBase>()?;
        range.SetMinimum(0.0)?;
        range.SetMaximum(1.0)?;
        bar.framework()?.SetMinHeight(f64::from(BAR))?;
        let line = Line::new()?;
        let stack = below(&line, &bar.element()?)?;
        stack.SetSpacing(f64::from(GAP))?;
        Ok(Self { stack, line, bar })
    }
}

fn progress_texts(props: Props<'_>) -> [&str; 2] {
    [props.label(), props.get("detail").unwrap_or_default()]
}

impl Kind for Progress {
    fn element(&self) -> Result<UIElement> {
        self.stack.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.bar.element()?])
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        self.line.set(progress_texts(props))?;
        let value = props.number("value");
        let state = props.get("state");
        self.bar.SetIsIndeterminate(value.is_none())?;
        self.bar.SetShowPaused(state == Some("paused"))?;
        self.bar.SetShowError(state == Some("error"))?;
        let value = value.unwrap_or(0.0).clamp(0.0, 1.0);
        self.bar.cast::<IRangeBase>()?.SetValue(value)
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let above = above(progress_texts(props), words);
        let gap = if above > 0.0 { GAP } else { 0.0 };
        [WIDTH, above + gap + BAR]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
