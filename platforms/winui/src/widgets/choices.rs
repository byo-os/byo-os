//! `radio-group` and `segmented`: one of several

use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::{Choice, Props};
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Kind, Words, tell};
use crate::values::Choices;
use crate::xaml::{Xaml, text};

/// What is chosen in a control, which it and those who listen to it share
#[derive(Clone)]
pub struct Chosen {
    node: NodeId,
    now: Arc<Mutex<Choices>>,
}

impl Chosen {
    pub fn new(node: NodeId) -> Self {
        Self {
            node,
            now: Arc::default(),
        }
    }

    /// It is never locked while XAML is called, as that may call back.
    fn lock(&self) -> MutexGuard<'_, Choices> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Take over what the props say. Returns the line that is chosen.
    pub fn set(&self, props: Props) -> Option<usize> {
        let values = props.options().into_iter().map(|choice| match choice {
            Choice::Option { value, .. } => Some(value.to_owned()),
            Choice::Separator => None,
        });
        let mut now = self.lock();
        now.set(values.collect(), props.get("value"));
        now.index()
    }

    /// The control shows this line as the one that is chosen.
    pub fn chose(&self, line: usize) {
        let value = self.lock().choose(line);
        if let Some(value) = value {
            tell(self.node, "change", vec![("value".to_owned(), value)]);
        }
    }

    pub fn index(&self) -> Option<usize> {
        self.lock().index()
    }
}

/// The names of all that one can choose
fn labels(props: Props) -> Vec<String> {
    let all = props.choices().into_iter();
    all.map(|(_, label)| label.to_owned()).collect()
}

/// Between those next to each other
const APART: f32 = 16.0;
/// The circle, and what is between that and its label
const CIRCLE: f32 = 28.0;
const HEIGHT: f32 = 32.0;

pub struct Radio {
    stack: StackPanel,
    /// So that only one of them is on
    group: String,
    chosen: Chosen,
    shown: RefCell<Buttons>,
}

#[derive(Default)]
struct Buttons {
    labels: Vec<String>,
    all: Vec<(ToggleButton, EventRevoker)>,
}

impl Radio {
    pub fn new(node: NodeId) -> Result<Self> {
        Ok(Self {
            stack: StackPanel::new()?,
            group: format!("byo {node}"),
            chosen: Chosen::new(node),
            shown: RefCell::default(),
        })
    }

    fn fill(&self, labels: &[String]) -> Result<Buttons> {
        let children = self.stack.children()?;
        children.Clear()?;
        let mut all = Vec::new();
        for (line, label) in labels.iter().enumerate() {
            let radio = RadioButton::new()?;
            radio.SetGroupName(&self.group)?;
            let framework = radio.framework()?;
            framework.SetMinWidth(0.0)?;
            framework.SetAllowFocusOnInteraction(false)?;
            radio.cast::<IContentControl>()?.SetContent(&text(label)?)?;
            let button: ToggleButton = radio.cast()?;
            let chosen = self.chosen.clone();
            let checked = button.Checked(move |_, _| chosen.chose(line))?;
            children.Append(&button.element()?)?;
            all.push((button, checked));
        }
        Ok(Buttons {
            labels: labels.into(),
            all,
        })
    }
}

impl Kind for Radio {
    fn element(&self) -> Result<UIElement> {
        self.stack.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        let shown = self.shown.borrow();
        shown.all.iter().map(|(b, _)| b.element()).collect()
    }

    /// The one that is on, or else the first
    fn focused(&self) -> Result<UIElement> {
        let shown = self.shown.borrow();
        let at = self.chosen.index().unwrap_or(0);
        match shown.all.get(at) {
            Some((button, _)) => button.element(),
            None => self.element(),
        }
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        let chosen = self.chosen.set(props);
        self.stack.SetOrientation(match props.has("inline") {
            true => Orientation::Horizontal,
            false => Orientation::Vertical,
        })?;
        self.stack.SetSpacing(match props.has("inline") {
            true => f64::from(APART),
            false => 0.0,
        })?;
        let labels = labels(props);
        if self.shown.borrow().labels != labels {
            let new = self.fill(&labels)?;
            self.shown.replace(new);
        }
        let all: Vec<ToggleButton> = {
            let shown = self.shown.borrow();
            shown.all.iter().map(|(b, _)| b.clone()).collect()
        };
        for (i, button) in all.iter().enumerate() {
            button.SetIsChecked(Some(Some(i) == chosen))?;
            button.control()?.SetIsEnabled(!props.has("disabled"))?;
        }
        Ok(())
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let widths = labels(props).into_iter().map(|l| CIRCLE + words(&l)[0]);
        let widths: Vec<f32> = widths.collect();
        let count = widths.len() as f32;
        match props.has("inline") {
            true => {
                let gaps = APART * (count - 1.0).max(0.0);
                [widths.iter().sum::<f32>() + gaps, HEIGHT]
            }
            false => [widths.into_iter().fold(0.0, f32::max), HEIGHT * count],
        }
    }
}

/// At both sides of a word in a `SelectorBar`
const AROUND: f32 = 12.0;
const BAR_HEIGHT: f32 = 40.0;

/// As `SelectorBar`, which WinUI has for both pages and views
pub struct Segmented {
    bar: SelectorBar,
    chosen: Chosen,
    shown: RefCell<(Vec<String>, Vec<SelectorBarItem>)>,
    _changed: EventRevoker,
}

impl Segmented {
    pub fn new(node: NodeId) -> Result<Self> {
        let bar = SelectorBar::new()?;
        let chosen = Chosen::new(node);
        let changed = bar.SelectionChanged({
            let chosen = chosen.clone();
            move |bar, _| {
                let line = bar.as_ref().map(|bar| {
                    let bar = bar.cast::<ISelectorBar>()?;
                    let mut at = 0;
                    // Without one, this is an error, as there is nothing.
                    let item = bar.SelectedItem()?;
                    let is_there = bar.Items()?.IndexOf(&item, &mut at)?;
                    Ok::<_, windows_core::Error>(is_there.then_some(at as usize))
                });
                if let Some(Ok(Some(line))) = line {
                    chosen.chose(line);
                }
            }
        })?;
        Ok(Self {
            bar,
            chosen,
            shown: RefCell::default(),
            _changed: changed,
        })
    }

    fn fill(&self, labels: &[String]) -> Result<Vec<SelectorBarItem>> {
        let items = self.bar.Items()?;
        items.Clear()?;
        let mut all = Vec::new();
        for label in labels {
            let item = SelectorBarItem::new()?;
            item.SetText(label)?;
            item.framework()?.SetAllowFocusOnInteraction(false)?;
            items.Append(&item)?;
            all.push(item);
        }
        Ok(all)
    }
}

impl Kind for Segmented {
    fn element(&self) -> Result<UIElement> {
        self.bar.element()
    }

    fn focused(&self) -> Result<UIElement> {
        let shown = self.shown.borrow();
        match shown.1.get(self.chosen.index().unwrap_or(0)) {
            Some(item) => item.element(),
            None => self.element(),
        }
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        let chosen = self.chosen.set(props);
        let labels = labels(props);
        if self.shown.borrow().0 != labels {
            let items = self.fill(&labels)?;
            self.shown.replace((labels, items));
        }
        let item = chosen.and_then(|i| self.shown.borrow().1.get(i).cloned());
        self.bar.SetSelectedItem(item.as_ref())
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let all = labels(props).into_iter();
        let width = all.map(|label| words(&label)[0] + 2.0 * AROUND).sum();
        [width, BAR_HEIGHT]
    }

    fn fitted(&self, _props: Props, size: [f32; 2], usual: [f32; 2]) -> [f32; 2] {
        // Its items come later than the bar, so at first, it says too little.
        [size[0].max(usual[0]), size[1]]
    }
}
