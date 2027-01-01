//! `checkbox` and `switch`

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, IInspectable, Interface, Ref, Result};

use super::{Env, Kind, Words, tell};
use crate::host::host;
use crate::xaml::{Xaml, text};

/// Between the box or switch and its label
const GAP: [f32; 2] = [8.0, 12.0];
const BOX: f32 = 20.0;
const SWITCH: f32 = 40.0;
const HEIGHT: f32 = 32.0;

/// Remember what the daemon has said, so that this doesn't come back as an event. None: it is neither on nor off.
fn know(node: NodeId, is_on: Option<bool>) {
    if let Some(host) = host() {
        host.know(node, is_on);
    }
}

/// One is different. Returns whether someone has done that.
fn turned(node: NodeId, is_on: bool) -> bool {
    let is_new = host().is_some_and(|host| host.know(node, Some(is_on)) != Some(is_on));
    if is_new {
        tell(
            node,
            "change",
            vec![("checked".to_owned(), is_on.to_string())],
        );
    }
    is_new
}

fn label(props: Props) -> Result<Option<IInspectable>> {
    let label = Some(props.label()).filter(|label| !label.is_empty());
    label.map(text).transpose()
}

pub struct Checkbox {
    check: ToggleButton,
    node: NodeId,
    _events: [EventRevoker; 2],
}

impl Checkbox {
    pub fn new(node: NodeId) -> Result<Self> {
        let check: ToggleButton = CheckBox::new()?.cast()?;
        check.framework()?.SetMinWidth(0.0)?;
        let changed = move |is_on: bool| {
            move |sender: Ref<IInspectable>, _: Ref<RoutedEventArgs>| {
                let was_mixed = host().is_some_and(|host| host.is_mixed(node));
                // Whoever presses one that is neither turns it on.
                let is_on = is_on || was_mixed;
                if turned(node, is_on)
                    && was_mixed
                    && let Some(check) =
                        sender.as_ref().and_then(|s| s.cast::<IToggleButton>().ok())
                {
                    let _ = check.SetIsChecked(Some(true));
                }
            }
        };
        let events = [
            check.Checked(changed(true))?,
            check.Unchecked(changed(false))?,
        ];
        Ok(Self {
            check,
            node,
            _events: events,
        })
    }
}

impl Kind for Checkbox {
    fn element(&self) -> Result<UIElement> {
        self.check.element()
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        let content = self.check.cast::<IContentControl>()?;
        content.SetContent(label(props)?.as_ref())?;
        let is_on = (!props.has("mixed")).then(|| props.has("checked"));
        know(self.node, is_on);
        self.check.SetIsChecked(is_on)
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let words = words(props.label());
        let gap = if words[0] > 0.0 { GAP[0] } else { 0.0 };
        [BOX + gap + words[0], HEIGHT.max(words[1])]
    }

    fn fitted(&self, props: Props, [width, height]: [f32; 2], _: [f32; 2]) -> [f32; 2] {
        // It has space for a label even without one.
        match props.label() {
            "" => [BOX, height],
            _ => [width, height],
        }
    }
}

/// With its label after it, where WinUI has “On” and “Off”
pub struct Switch {
    switch: ToggleSwitch,
    node: NodeId,
    _toggled: EventRevoker,
}

impl Switch {
    pub fn new(node: NodeId) -> Result<Self> {
        let switch = ToggleSwitch::new()?;
        switch.framework()?.SetMinWidth(0.0)?;
        let toggled = switch.Toggled(move |sender, _| {
            let switch = sender.as_ref().and_then(|s| s.cast::<IToggleSwitch>().ok());
            if let Some(Ok(is_on)) = switch.map(|switch| switch.IsOn()) {
                turned(node, is_on);
            }
        })?;
        Ok(Self {
            switch,
            node,
            _toggled: toggled,
        })
    }
}

impl Kind for Switch {
    fn element(&self) -> Result<UIElement> {
        self.switch.element()
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        // Without any, there would be “On” and “Off”.
        let label = text(props.label())?;
        self.switch.SetOnContent(&label)?;
        self.switch.SetOffContent(&label)?;
        let is_on = props.has("checked");
        know(self.node, Some(is_on));
        self.switch.SetIsOn(is_on)
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let words = words(props.label());
        let gap = if words[0] > 0.0 { GAP[1] } else { 0.0 };
        [SWITCH + gap + words[0], HEIGHT.max(words[1])]
    }

    fn fitted(&self, props: Props, [width, height]: [f32; 2], _: [f32; 2]) -> [f32; 2] {
        match props.label() {
            "" => [SWITCH, height],
            _ => [width, height],
        }
    }
}
