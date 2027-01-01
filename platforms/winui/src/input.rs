//! Pointers and fingers. XAML gives those over controls to them, all others are for the engine.

use std::collections::HashMap;

use byo_compositor::engine::{Input, NodeId, Phase};
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, IInspectable, Interface, Ref, Result};

use crate::host::{Happened, Host, host};
use crate::values::is_scrolling;
use crate::widgets::{button, takes_pointers};
use crate::xaml::{OrSay, Xaml, hear_pointer};

/// A finger that goes further than this scrolls, and presses nothing.
const SLOP: f32 = 10.0;

/// What a wheel says for each step
const STEP: f32 = 120.0;

#[derive(Default)]
pub struct Pointers {
    /// Buttons that are down, and whether the engine knows that
    down: Vec<(&'static str, bool)>,
    fingers: HashMap<u32, Finger>,
}

struct Finger {
    from: (f32, f32),
    /// The control that it is on, until it goes too far
    native: Option<NodeId>,
    /// It stays on that, wherever it goes.
    is_kept: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Pressed,
    Moved,
    Released,
    Exited,
    Lost,
    Cancelled,
    Wheel,
}

/// Hear about all pointers in a window.
pub fn listen(root: &Canvas, window: NodeId) -> Result<Vec<EventRevoker>> {
    let hear = move |what: What| {
        move |sender: Ref<IInspectable>, args: Ref<PointerRoutedEventArgs>| {
            let (Some(host), Some(sender), Some(args)) = (host(), sender.as_ref(), args.as_ref())
            else {
                return;
            };
            host.pointer(window, what, sender, args)
                .or_say("follow a pointer");
        }
    };
    let ui = root.ui()?;
    // Controls keep these for themselves, but fingers on them may still begin to scroll.
    for (event, what) in [
        (UIElement::PointerPressedEvent()?, What::Pressed),
        (UIElement::PointerReleasedEvent()?, What::Released),
    ] {
        hear_pointer(&ui, &event, hear(what))?;
    }
    Ok(vec![
        ui.PointerMoved(hear(What::Moved))?,
        ui.PointerExited(hear(What::Exited))?,
        ui.PointerCaptureLost(hear(What::Lost))?,
        ui.PointerCanceled(hear(What::Cancelled))?,
        ui.PointerWheelChanged(hear(What::Wheel))?,
    ])
}

fn pressed(now: &IPointerPointProperties) -> Result<Vec<&'static str>> {
    let all = [
        ("left", now.IsLeftButtonPressed()?),
        ("right", now.IsRightButtonPressed()?),
        ("middle", now.IsMiddleButtonPressed()?),
        ("back", now.IsXButton1Pressed()?),
        ("forward", now.IsXButton2Pressed()?),
    ];
    Ok(all.into_iter().filter(|b| b.1).map(|b| b.0).collect())
}

impl Host {
    /// The control at the front there, if pointers are for it and not for the engine
    fn native_at(&self, window: NodeId, (x, y): (f32, f32)) -> Option<NodeId> {
        let scene = self.scene.borrow();
        let found = scene.at(window, x, y)?;
        let widget = scene.widget(found)?;
        takes_pointers(&widget.name).then_some(found)
    }

    fn pointer(
        &self,
        window: NodeId,
        what: What,
        root: &IInspectable,
        args: &PointerRoutedEventArgs,
    ) -> Result<()> {
        let args: IPointerRoutedEventArgs = args.cast()?;
        let root: UIElement = root.cast()?;
        let point: IPointerPoint = args.GetCurrentPoint(&root)?.cast()?;
        let Point { x, y } = point.Position()?;
        let pointer = args.Pointer()?;
        let ui: IUIElement = root.cast()?;
        let is_finger = point.PointerDeviceType()? == PointerDeviceType::Touch;
        if self.has_menu() && (!is_finger || what == What::Pressed) {
            // It is for the menu, which can be larger than the window. What has opened it gets nothing more, either.
            self.pointers
                .borrow_mut()
                .down
                .retain(|(_, is_ours)| *is_ours);
            return Ok(());
        }
        if is_finger {
            let phase = match what {
                What::Pressed => Phase::Start,
                What::Moved => Phase::Move,
                What::Released => Phase::End,
                What::Cancelled => Phase::Cancel,
                _ => return Ok(()),
            };
            if self.finger(window, point.PointerId()?, phase, (x, y)) {
                // From now on, all of it comes here.
                ui.CapturePointer(&pointer)?;
            }
            return Ok(());
        }
        let now: IPointerPointProperties = point.Properties()?.cast()?;
        match what {
            What::Pressed | What::Moved | What::Released => {
                self.input(Input::Pointer { window, x, y });
                let row = self.scene.borrow().row_at(window, (x, y));
                self.over_row(row);
                let had = self.has_buttons();
                self.buttons(window, (x, y), &pressed(&now)?);
                let has = self.has_buttons();
                if has && !had {
                    ui.CapturePointer(&pointer)?;
                } else if had && !has {
                    ui.ReleasePointerCapture(&pointer)?;
                }
            }
            What::Exited => {
                // It can also have left something in the window.
                let size = ui.RenderSize()?;
                let is_inside = x >= 0.0 && y >= 0.0 && x < size.width && y < size.height;
                if !is_inside || self.is_on_buttons(window, (x, y)) {
                    self.input(Input::Leave { window });
                    self.over_row(None);
                }
            }
            What::Lost | What::Cancelled => self.let_go(window),
            What::Wheel => {
                let by = now.MouseWheelDelta()? as f32 / STEP;
                let (by_x, by_y) = match now.IsHorizontalMouseWheel()? {
                    true => (-by, 0.0),
                    false => (0.0, by),
                };
                self.input(Input::Pointer { window, x, y });
                self.input(Input::Scroll {
                    window,
                    x: by_x,
                    y: by_y,
                    is_exact: false,
                    phase: Phase::Move,
                });
                args.SetHandled(true)?;
            }
        }
        Ok(())
    }

    /// Whether the engine knows of a button that is down
    fn has_buttons(&self) -> bool {
        self.pointers.borrow().down.iter().any(|(_, known)| *known)
    }

    /// Look which buttons are different. XAML only says so for the first one, and that the pointer has moved for others.
    fn buttons(&self, window: NodeId, at: (f32, f32), now: &[&'static str]) {
        let before = self.pointers.borrow().down.clone();
        for button in now {
            if before.iter().any(|(known, _)| known == button) {
                continue;
            }
            self.uses_keys.set(false);
            self.pane.untouched();
            // What is unfinished stays where it is.
            self.finish_writing(window);
            let native = self.native_at(window, at);
            let is_ours = native.is_none();
            self.pointers.borrow_mut().down.push((button, is_ours));
            if is_ours {
                self.input(Input::Button {
                    window,
                    button: (*button).to_owned(),
                    down: true,
                });
            } else if let Some(node) = native.filter(|_| *button == "left") {
                self.give_focus(node);
            }
        }
        for (button, is_ours) in before {
            if now.contains(&button) {
                continue;
            }
            self.pointers
                .borrow_mut()
                .down
                .retain(|(known, _)| *known != button);
            if is_ours {
                self.input(Input::Button {
                    window,
                    button: button.to_owned(),
                    down: false,
                });
            }
        }
    }

    /// Windows, a menu or a dialog has all pointers from now on, and doesn't say when they are released.
    pub fn leave_pointers(&self, window: NodeId) {
        let root = self.windows.try_borrow().ok().and_then(|windows| {
            let window = windows.get(&window)?;
            Some(window.view.root.clone())
        });
        if let Some(root) = root {
            let released = root.ui().and_then(|ui| ui.ReleasePointerCaptures());
            released.or_say("leave the pointer to something else");
        }
        self.let_go(window);
    }

    /// Something else has the pointer now, such as the frame of the window.
    fn let_go(&self, window: NodeId) {
        let down = {
            let mut pointers = self.pointers.borrow_mut();
            let ours = pointers.down.extract_if(.., |(_, is_ours)| *is_ours);
            ours.collect::<Vec<_>>()
        };
        for (button, _) in down {
            self.input(Input::Button {
                window,
                button: button.to_owned(),
                down: false,
            });
        }
    }

    /// Someone has pressed a control, which gives the focus to most of them.
    fn give_focus(&self, node: NodeId) {
        let takes_it = {
            let scene = self.scene.borrow();
            scene.widget(node).is_some_and(|widget| {
                let props = Props(&widget.props);
                let is_one = match widget.name.as_str() {
                    "button" => props.get("variant") != Some("plain") && !button::is_tool(props),
                    // Its arrows don't without a field.
                    "stepper" => props.get("text").is_some(),
                    "segmented" => false,
                    _ => true,
                };
                is_one && props.has("focusable") && !props.has("disabled")
            })
        };
        if takes_it {
            self.input(Input::TakeFocus { node });
        }
    }

    fn finger_is_on_slider(&self, finger: u32) -> bool {
        let pointers = self.pointers.borrow();
        let native = pointers.fingers.get(&finger).and_then(|f| f.native);
        let scene = self.scene.borrow();
        let widget = native.and_then(|id| scene.widget(id));
        widget.is_some_and(|widget| widget.name == "slider")
    }

    /// The pointer is in this row of a sidebar now, or in none.
    fn over_row(&self, row: Option<NodeId>) {
        if self.row.replace(row) != row {
            self.happened(Happened::OverRow);
        }
    }

    /// Returns whether it is only for the engine from now on.
    fn finger(&self, window: NodeId, finger: u32, phase: Phase, at: (f32, f32)) -> bool {
        let mut phase = phase;
        let mut is_ours = false;
        match phase {
            Phase::Start => {
                self.uses_keys.set(false);
                let native = self.native_at(window, at);
                is_ours = native.is_none();
                let new = Finger {
                    from: at,
                    native,
                    is_kept: false,
                };
                self.pointers.borrow_mut().fingers.insert(finger, new);
            }
            Phase::Move => {
                let is_slider = self.finger_is_on_slider(finger);
                let left = {
                    let mut pointers = self.pointers.borrow_mut();
                    let Some(known) = pointers.fingers.get_mut(&finger) else {
                        return false;
                    };
                    let way = [at.0 - known.from.0, at.1 - known.from.1];
                    let is_kept = known.is_kept;
                    let scrolls = is_scrolling(way, SLOP, is_slider) && !is_kept;
                    // Once it drags a slider, it goes on with that.
                    known.is_kept |= !scrolls && way[0].hypot(way[1]) > SLOP;
                    known.native.take_if(|_| scrolls)
                };
                if let Some(node) = left {
                    // So that it doesn't press it
                    self.stop(node);
                    is_ours = true;
                }
            }
            Phase::End | Phase::Cancel => {
                let known = self.pointers.borrow_mut().fingers.remove(&finger);
                let Some(known) = known else {
                    return false;
                };
                if matches!(phase, Phase::End) {
                    self.pane.touched(window, at);
                }
                if let Some(node) = known.native {
                    if matches!(phase, Phase::End) {
                        self.give_focus(node);
                    }
                    // So that it isn't a press for the engine as well
                    phase = Phase::Cancel;
                }
            }
        }
        let (x, y) = at;
        self.input(Input::Touch {
            window,
            finger: u64::from(finger),
            phase,
            x,
            y,
        });
        is_ours
    }
}
