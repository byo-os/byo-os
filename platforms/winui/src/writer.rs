//! Input methods, the emoji panel and so on. They only work with a field of XAML, so there is one in each window that nobody sees. It has
//! the focus while something takes text, and is where the caret is, as lists of words open next to it. The app shows the text itself.

use std::cell::{Cell, RefCell};

use byo_compositor::engine::{Input, NodeId, Typing};
use byo_host_win32::ime::is_wanted;
use byo_host_win32::keys::characters;
use byo_host_win32::scene::Scene;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Result};

use crate::draft::{Draft, New};
use crate::host::{Host, host};
use crate::keyboard::keys;
use crate::xaml::{OrSay, Xaml, edges};

/// How high letters are in a line
const LETTERS: f64 = 0.75;

/// What takes text now
#[derive(Default)]
pub struct Writing {
    typing: RefCell<Typing>,
    draft: RefCell<Draft>,
    /// Something else takes it than before.
    is_other: Cell<bool>,
}

impl Writing {
    pub fn typing_changed(&self, new: Typing) {
        let old = self.typing.replace(new);
        let new = self.typing.borrow();
        let is_same = old.is_on == new.is_on && old.node == new.node && old.purpose == new.purpose;
        if !is_same {
            self.is_other.set(true);
        }
    }

    pub fn takes_text(&self) -> bool {
        self.typing.borrow().is_on
    }

    pub fn is_composing(&self) -> bool {
        self.draft.borrow().is_composing()
    }

    /// Whether the field of this window has to have the focus. That of passwords gets its letters from keys only.
    pub fn is_wanted_in(&self, scene: &Scene, window: NodeId) -> bool {
        let typing = self.typing.borrow();
        let node = typing.node.filter(|_| is_wanted(&typing));
        node.is_some_and(|node| scene.window_of(node) == Some(window))
    }
}

/// What the field is for, and where
#[derive(Clone, Debug, PartialEq)]
struct Place {
    purpose: Option<String>,
    name: String,
    caret: [f32; 4],
}

pub struct Writer {
    field: TextBox,
    place: RefCell<Option<Place>>,
    _keys: [EventRevoker; 2],
    _events: [EventRevoker; 4],
}

/// Which keys a keyboard on the screen has
fn scope(purpose: Option<&str>) -> Result<InputScope> {
    let value = match purpose {
        Some("email") => InputScopeNameValue::EmailSmtpAddress,
        Some("number") => InputScopeNameValue::Number,
        Some("search") => InputScopeNameValue::Search,
        Some("tel") => InputScopeNameValue::TelephoneNumber,
        Some("url") => InputScopeNameValue::Url,
        _ => InputScopeNameValue::Default,
    };
    let scope = InputScope::new()?;
    scope
        .Names()?
        .Append(&InputScopeName::CreateInstance(value)?)?;
    Ok(scope)
}

/// Say what is new in the field. `part` is where the unfinished text begins, and how long it is.
fn hear(window: NodeId, field: Option<&TextBox>, part: Option<(i32, i32)>) {
    if let (Some(host), Some(field)) = (host(), field) {
        let part = part.map(|(a, b)| [a, b].map(|v| usize::try_from(v).unwrap_or(0)));
        let heard = host.wrote(window, field, part.map(|[a, b]| (a, b)));
        heard.or_say("read what was written");
    }
}

impl Writer {
    pub fn new(window: NodeId) -> Result<Self> {
        let field = TextBox::new()?;
        field.SetIsSpellCheckEnabled(false)?;
        field.SetIsTextPredictionEnabled(false)?;
        let control = field.control()?;
        control.SetPadding(edges([0.0; 4]))?;
        control.SetBorderThickness(edges([0.0; 4]))?;
        let framework = field.framework()?;
        framework.SetMinWidth(0.0)?;
        framework.SetMinHeight(0.0)?;
        framework.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        framework.SetVerticalAlignment(VerticalAlignment::Top)?;
        let ui = field.ui()?;
        ui.SetOpacity(0.0)?;
        ui.SetIsHitTestVisible(false)?;
        // Only we give it the focus.
        ui.SetIsTabStop(true)?;
        ui.SetUseSystemFocusVisuals(false)?;
        let events = [
            field.TextChanging(move |field, _| {
                // While something is unfinished, the field says where that is right after.
                if host().is_some_and(|host| !host.writing.is_composing()) {
                    hear(window, field.as_ref(), None);
                }
            })?,
            field.TextCompositionStarted(move |_, _| {
                if let Some(host) = host() {
                    host.typist.borrow_mut().composes();
                    host.writing.draft.borrow_mut().begin();
                }
            })?,
            field.TextCompositionChanged(move |field, args| {
                let Some(args) = args.as_ref() else {
                    return;
                };
                let part = || Ok::<_, windows_core::Error>((args.StartIndex()?, args.Length()?));
                let part = part().or_say("read what is unfinished");
                if part.is_some() {
                    hear(window, field.as_ref(), part);
                }
            })?,
            field.TextCompositionEnded(move |field, _| hear(window, field.as_ref(), None))?,
        ];
        Ok(Self {
            _keys: keys(&ui, window)?,
            field,
            place: RefCell::default(),
            _events: events,
        })
    }

    pub fn element(&self) -> Result<UIElement> {
        self.field.element()
    }

    fn put(&self, place: Place) -> Result<()> {
        if self.place.borrow().as_ref() == Some(&place) {
            return Ok(());
        }
        let old = self.place.replace(Some(place.clone()));
        if old.as_ref().is_none_or(|old| old.purpose != place.purpose) {
            self.field
                .SetInputScope(&scope(place.purpose.as_deref())?)?;
        }
        AutomationProperties::SetName(&self.field.element()?, &place.name)?;
        let [x, y, width, height] = place.caret.map(f64::from);
        let framework = self.field.framework()?;
        framework.SetMargin(edges([x, y, 0.0, 0.0]))?;
        framework.SetWidth(width.max(1.0))?;
        framework.SetHeight(height.max(1.0))?;
        self.field
            .control()?
            .SetFontSize((height * LETTERS).clamp(1.0, 200.0))
    }
}

impl Host {
    /// Put the field where the caret is, and forget what was unfinished somewhere else.
    pub fn place_writer(&self) {
        if self.writing.is_other.take() {
            self.end_writing(false);
        }
        // The list of words stays where the word began.
        if self.writing.is_composing() {
            return;
        }
        let scene = self.scene.borrow();
        let typing = self.writing.typing.borrow();
        let Some(node) = typing.node.filter(|_| is_wanted(&typing)) else {
            return;
        };
        let (Some(place), Some(element)) = (scene.place(node), scene.get(node)) else {
            return;
        };
        let [x, y, width, height] = place.rect();
        let caret = match typing.caret {
            Some([cx, cy, cw, ch]) => [x + cx, y + cy, cw, ch],
            None => [x, y, width, height],
        };
        let name = element.aria.get("aria-label").cloned().unwrap_or_default();
        let new = Place {
            purpose: typing.purpose.clone(),
            name,
            caret,
        };
        let windows = self.windows.borrow();
        if let Some(window) = windows.get(&place.window) {
            let put = window.holder.writer.put(new);
            put.or_say("put the field for input methods at the caret");
        }
    }

    /// Take what the last key has written. XAML may only say so after the next one.
    pub fn read_writer(&self, window: NodeId) {
        let is_typed = {
            let typing = self.writing.typing.borrow();
            is_wanted(&typing) && !self.writing.is_composing()
        };
        let field = match self.windows.try_borrow() {
            Ok(windows) if is_typed => windows.get(&window).map(|w| w.holder.writer.field.clone()),
            _ => None,
        };
        hear(window, field.as_ref(), None);
    }

    /// There is something new in the field, in the middle of what Windows does with it.
    fn wrote(&self, window: NodeId, field: &TextBox, part: Option<(usize, usize)>) -> Result<()> {
        let text: Vec<u16> = field.Text()?.encode_utf16().collect();
        let caret = usize::try_from(field.SelectionStart()?).unwrap_or(0);
        let New {
            finished,
            is_composed,
            unfinished,
        } = self.writing.draft.borrow_mut().read(&text, part, caret);
        if !finished.is_empty() && is_composed {
            self.input(Input::Text {
                text: String::from_utf16_lossy(&finished),
            });
        } else {
            for unit in finished {
                let said = self.typist.borrow_mut().letter(unit);
                self.type_out(window, said);
            }
        }
        if let Some((text, caret)) = unfinished {
            self.input(Input::Compose {
                text: String::from_utf16_lossy(&text),
                caret: characters(&text, caret),
            });
        }
        if part.is_none() && !text.is_empty() {
            let field = field.clone();
            // Nobody can change the text in the middle of this.
            self.later(move || {
                if host().is_some_and(|host| !host.writing.is_composing()) {
                    field
                        .SetText("")
                        .or_say("empty the field for input methods");
                }
            });
        }
        Ok(())
    }

    /// Finish what an input method has, before someone presses somewhere else.
    pub fn finish_writing(&self, window: NodeId) {
        if self.active.get() == Some(window) {
            self.end_writing(true);
        }
    }

    fn end_writing(&self, is_kept: bool) {
        let Some(text) = self.writing.draft.borrow_mut().end() else {
            return;
        };
        if is_kept && !text.is_empty() {
            self.input(Input::Text {
                text: String::from_utf16_lossy(&text),
            });
        }
        self.input(Input::Compose {
            text: String::new(),
            caret: 0,
        });
        let Ok(windows) = self.windows.try_borrow() else {
            return;
        };
        let fields = windows.values().map(|w| w.holder.writer.field.clone());
        let fields: Vec<TextBox> = fields.collect();
        drop(windows);
        // This also ends it for the input method.
        let mut is_empty = true;
        for field in fields {
            let emptied = field.SetText("").and_then(|()| field.Text());
            let left = emptied.or_say("empty the field for input methods");
            is_empty &= left.is_some_and(|text| text.is_empty());
        }
        // Nobody says so if it was empty already. Otherwise, what is left in it is still dropped.
        if is_empty {
            self.writing.draft.borrow_mut().read(&[], None, 0);
        }
    }
}
