//! `select`, as `ComboBox`

use std::cell::RefCell;

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::{Choice, Props};
use byo_winui_bindings::*;
use windows_collections::IVector;
use windows_core::{EventRevoker, IInspectable, Interface, Result};

use super::choices::Chosen;
use super::{Env, Kind, Words, button};
use crate::host::host;
use crate::signs::Sign;
use crate::xaml::{Xaml, edges, text};

/// What is before the text, and the arrow with all around it
const START: f32 = 12.0;
const END: f32 = 38.0;
const HEIGHT: f32 = 32.0;
const GAP: f32 = 8.0;

#[derive(Clone, PartialEq)]
enum Line {
    Separator,
    Option { label: String, sign: Option<Sign> },
}

pub struct Select {
    combo: ComboBox,
    chosen: Chosen,
    shown: RefCell<Vec<Line>>,
    _events: [EventRevoker; 3],
}

fn lines(props: Props, env: &Env) -> Vec<Line> {
    // Icons are only for lines that can be chosen, in their order.
    let mut icons = props.get("icons").unwrap_or_default().split('\n');
    let line = |choice| match choice {
        Choice::Separator => Line::Separator,
        Choice::Option { label, .. } => Line::Option {
            label: label.to_owned(),
            sign: icons.next().and_then(|icon| Sign::of(icon, env)),
        },
    };
    props.options().into_iter().map(line).collect()
}

fn content(label: &str, sign: Option<Sign>, env: &Env) -> Result<IInspectable> {
    let Some(sign) = sign else {
        return text(label);
    };
    let words = TextBlock::new()?;
    words.SetText(label)?;
    let row = StackPanel::new()?;
    row.SetOrientation(Orientation::Horizontal)?;
    row.SetSpacing(f64::from(GAP))?;
    let children = row.children()?;
    children.Append(&sign.icon(button::ICON, env)?.element()?)?;
    children.Append(&words.element()?)?;
    row.cast()
}

fn item(line: &Line, env: &Env) -> Result<ComboBoxItem> {
    let item = ComboBoxItem::new()?;
    let holder = item.cast::<IContentControl>()?;
    match line {
        Line::Option { label, sign } => {
            holder.SetContent(&content(label, *sign, env)?)?;
            AutomationProperties::SetName(&item.element()?, label)?;
        }
        Line::Separator => {
            holder.SetContent(&MenuFlyoutSeparator::new()?.cast::<IInspectable>()?)?;
            let control = item.control()?;
            control.SetIsEnabled(false)?;
            control.SetPadding(edges([0.0; 4]))?;
            control.SetHorizontalContentAlignment(HorizontalAlignment::Stretch)?;
            item.framework()?.SetMinHeight(0.0)?;
            item.ui()?.SetIsHitTestVisible(false)?;
        }
    }
    Ok(item)
}

impl Select {
    pub fn new(node: NodeId) -> Result<Self> {
        let combo = ComboBox::new()?;
        let chosen = Chosen::new(node);
        let changed = combo.cast::<ISelector>()?.SelectionChanged({
            let chosen = chosen.clone();
            move |sender, _| {
                let selector = sender.as_ref().and_then(|s| s.cast::<ISelector>().ok());
                let line = selector.and_then(|s| s.SelectedIndex().ok());
                if let Some(line) = line.and_then(|line| usize::try_from(line).ok()) {
                    chosen.chose(line);
                }
            }
        })?;
        let opened = combo.DropDownOpened(move |_, _| {
            if let Some(host) = host() {
                host.menu.set(Some(node));
            }
        })?;
        let closed = combo.DropDownClosed(move |_, _| {
            if let Some(host) = host() {
                host.menu_closed(node);
            }
        })?;
        Ok(Self {
            combo,
            chosen,
            shown: RefCell::default(),
            _events: [changed, opened, closed],
        })
    }

    fn fill(&self, lines: &[Line], env: &Env) -> Result<()> {
        let items = self.combo.cast::<IItemsControl>()?.Items()?;
        let items: IVector<IInspectable> = items.cast()?;
        items.Clear()?;
        for line in lines {
            items.Append(&item(line, env)?.cast::<IInspectable>()?)?;
        }
        Ok(())
    }
}

impl Kind for Select {
    fn element(&self) -> Result<UIElement> {
        self.combo.element()
    }

    /// Its menu only stays open if it can have the focus itself.
    fn needs_focus(&self) -> bool {
        true
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        let chosen = self.chosen.set(props);
        let lines = lines(props, env);
        if *self.shown.borrow() != lines {
            self.fill(&lines, env)?;
            self.shown.replace(lines);
        }
        let placeholder = props.get("placeholder").unwrap_or_default();
        self.combo.SetPlaceholderText(placeholder)?;
        let line = chosen.and_then(|line| i32::try_from(line).ok());
        self.combo
            .cast::<ISelector>()?
            .SetSelectedIndex(line.unwrap_or(-1))
    }

    fn open(&self) -> Result<()> {
        self.combo.SetIsDropDownOpen(true)
    }

    fn usual(&self, props: Props, env: &Env, words: Words) -> [f32; 2] {
        if let Some(width) = props.number("width") {
            return [width.clamp(0.0, 4096.0) as f32, HEIGHT];
        }
        let widths = lines(props, env).into_iter().map(|line| match line {
            Line::Separator => 0.0,
            Line::Option { label, sign } => {
                let icon = if sign.is_some() {
                    button::ICON + GAP
                } else {
                    0.0
                };
                icon + words(&label)[0]
            }
        });
        let placeholder = props.get("placeholder").unwrap_or_default();
        let widest = widths.fold(words(placeholder)[0], f32::max);
        [START + widest + END, HEIGHT]
    }

    /// It only says how wide what is chosen is, and would get another width with each choice.
    fn fitted(&self, _props: Props, size: [f32; 2], usual: [f32; 2]) -> [f32; 2] {
        [usual[0], size[1]]
    }
}
