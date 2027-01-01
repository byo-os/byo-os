//! How large widgets want to be. Controls that nobody sees are asked for that.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use byo_compositor::engine::{Asking, Measured, Widgets};
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Native, button, group, is_native, style};
use crate::host::{Happened, host};
use crate::xaml::{OrSay, Xaml, canvas};

/// Where the controls are that are only measured. They get their templates once this is in a window.
pub struct Bench {
    place: Canvas,
    controls: RefCell<HashMap<String, Native>>,
    words: TextBlock,
    /// It knows what its arrows are called in the language of Windows, which is asked once.
    numbers: RefCell<Option<NumberBox>>,
    /// It was said once that there are no templates yet.
    has_said: Cell<bool>,
    _loaded: EventRevoker,
}

const ANY: Size = Size {
    width: f32::INFINITY,
    height: f32::INFINITY,
};

impl Bench {
    pub fn new() -> Result<Self> {
        let place = canvas()?;
        let ui = place.ui()?;
        ui.SetOpacity(0.0)?;
        ui.SetIsHitTestVisible(false)?;
        // From now on, what was measured is right.
        let loaded = place.framework()?.Loaded(|_, _| {
            if let Some(host) = host() {
                host.happened(Happened::CanMeasure);
            }
        })?;
        let numbers = NumberBox::new().and_then(|numbers| {
            numbers.SetSpinButtonPlacementMode(NumberBoxSpinButtonPlacementMode::Inline)?;
            numbers.ui()?.SetIsTabStop(false)?;
            place.children()?.Append(&numbers.element()?)?;
            Ok(numbers)
        });
        Ok(Self {
            numbers: RefCell::new(numbers.or_say("make a field for numbers")),
            place,
            controls: RefCell::default(),
            words: TextBlock::new()?,
            has_said: Cell::new(false),
            _loaded: loaded,
        })
    }

    /// What screen readers call the two arrows of a field for numbers. It is known once controls have their templates.
    pub fn arrows(&self) -> Option<[String; 2]> {
        let numbers = self.numbers.take()?;
        let element = numbers.element().ok()?;
        // It names them while it gets its template.
        let has_template = numbers
            .control()
            .and_then(|control| control.ApplyTemplate());
        has_template.or_say("give a field for numbers its template");
        let name = |part: &str| {
            let button = part_of(&element, part).ok()??;
            let name = AutomationProperties::GetName(&button).ok()?;
            Some(name).filter(|name| !name.is_empty())
        };
        let found = name("UpSpinButton").zip(name("DownSpinButton"));
        let children = self.place.children().and_then(|all| {
            let mut at = 0;
            match all.IndexOf(&element, &mut at)? {
                true => all.RemoveAt(at),
                false => Ok(()),
            }
        });
        children.or_say("put a field for numbers away");
        if found.is_none() {
            eprintln!("WinUI doesn’t say what the arrows of a field for numbers are called");
        }
        found.map(|(up, down)| [up, down])
    }

    /// Put it into a window, or into another one.
    pub fn put_into(&self, root: &Canvas) -> Result<()> {
        root.children()?.InsertAt(0, &self.place.element()?)
    }

    pub fn leave(&self, root: &Canvas) -> Result<()> {
        let all = root.children()?;
        let mut at = 0;
        if all.IndexOf(&self.place.element()?, &mut at)? {
            all.RemoveAt(at)?;
        }
        Ok(())
    }

    fn words(&self, text: &str) -> Result<[f32; 2]> {
        if text.is_empty() {
            return Ok([0.0; 2]);
        }
        self.words.SetText(text)?;
        let ui = self.words.ui()?;
        ui.Measure(ANY)?;
        let size = ui.DesiredSize()?;
        Ok([size.width, size.height])
    }

    fn measure(&self, name: &str, props: Props, env: &Env) -> Result<[f32; 2]> {
        let key = format!("{name} {}", style(name, props, env));
        let mut controls = self.controls.borrow_mut();
        let native = match controls.get(&key) {
            Some(native) => native,
            None => {
                let new = Native::of(name, props, 0, env)?;
                let element = new.element()?;
                // Nobody gets to it with the keyboard or a screen reader.
                element.ui()?.SetIsTabStop(false)?;
                AutomationProperties::SetAccessibilityView(&element, AccessibilityView::Raw)?;
                self.place.children()?.Append(&element)?;
                controls.entry(key).or_insert(new)
            }
        };
        let words = |text: &str| self.words(text).or_say("measure words").unwrap_or_default();
        let usual = native.kind.usual(props, env, &words);
        if !native.kind.is_measured() {
            return Ok(usual);
        }
        native.kind.set(props, env)?;
        let ui = native.element()?.cast::<IUIElement>()?;
        ui.InvalidateMeasure()?;
        ui.Measure(ANY)?;
        let size = ui.DesiredSize()?;
        // Without a template, there is nothing in it.
        if size.width >= 8.0 && size.height >= 8.0 {
            return Ok(native.kind.fitted(props, [size.width, size.height], usual));
        }
        if !self.has_said.replace(true) {
            eprintln!("controls have no templates yet, so their sizes are the usual ones");
        }
        Ok(usual)
    }
}

/// A part of the template of something
fn part_of(element: &UIElement, name: &str) -> Result<Option<UIElement>> {
    for i in 0..VisualTreeHelper::GetChildrenCount(element)? {
        let Ok(child) = VisualTreeHelper::GetChild(element, i)?.cast::<UIElement>() else {
            continue;
        };
        if child.framework()?.Name()? == name {
            return Ok(Some(child));
        }
        if let Some(found) = part_of(&child, name)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

pub struct Sizes {
    pub bench: Rc<Bench>,
    pub env: Env,
}

impl Widgets for Sizes {
    fn measure(&mut self, widget: &Asking) -> Measured {
        let props = Props(&widget.props.0);
        if !is_native(widget.name, props) {
            return Measured::default();
        }
        let size = self.bench.measure(widget.name, props, &self.env);
        let Some(size) = size.or_say("measure a control") else {
            return Measured::default();
        };
        // Less than a pixel less would already cut off a letter.
        let [width, height] = size.map(|v| (v * widget.scale).ceil() / widget.scale);
        // What isn't in a toolbar any more because of its width is up to the daemon.
        let can_shrink = match widget.name {
            "button" => !button::is_tool(props),
            name => matches!(
                name,
                "checkbox" | "switch" | "select" | "slider" | "progress-bar"
            ),
        };
        Measured {
            width,
            height,
            min_width: can_shrink.then_some(width.min(40.0)),
            // The name of a group is below what is in it.
            insets: match widget.name {
                "button-group" => [0.0, 0.0, group::CAPTION, 0.0],
                _ => [0.0; 4],
            },
            ..Default::default()
        }
    }
}
