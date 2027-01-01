//! Dialogs for colors and fonts: `ChooseColor` and `ChooseFont`. They say what was chosen only at the end.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result};

use super::{Answer, Asked, Link, Shown, attach};
use crate::theme::{message_font, wide};
use crate::widgets::Props;
use crate::window;

/// What programs call the font of the system in which all letters are as wide as each other, and the one that Windows has for that
const MONOSPACE: &str = "monospace";
const USUAL_MONOSPACE: &str = "Consolas";

/// The colors that people have put into the boxes of the dialog. Windows leaves it to programs to keep them.
static OWN_COLORS: Mutex<[COLORREF; 16]> = Mutex::new([COLORREF(0xff_ff_ff); 16]);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Color {
    title: String,
    value: COLORREF,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Font {
    title: String,
    /// As the app has said it
    family: String,
    size: f64,
    weight: i32,
    is_italic: bool,
    stretch: f64,
    is_monospaced: bool,
}

impl Color {
    pub fn of(props: Props) -> Self {
        let value = props
            .get("value")
            .unwrap_or_default()
            .strip_prefix('#')
            .unwrap_or_default();
        let value = u32::from_str_radix(value.get(..6).unwrap_or_default(), 16).unwrap_or(0);
        Self {
            title: props.get("title").unwrap_or_default().to_owned(),
            // Windows has red at the other end.
            value: COLORREF(value.swap_bytes() >> 8),
        }
    }
}

fn hex(color: COLORREF) -> String {
    format!("#{:06x}", color.0.swap_bytes() >> 8)
}

impl Font {
    pub fn of(props: Props) -> Self {
        let number = |name, usual| {
            let number = props.get(name).unwrap_or_default().parse::<f64>().ok();
            number.filter(|n| *n > 0.0).unwrap_or(usual)
        };
        Self {
            title: props.get("title").unwrap_or_default().to_owned(),
            family: props.get("family").unwrap_or_default().to_owned(),
            size: number("size", 14.0),
            weight: number("weight", 400.0).clamp(1.0, 999.0) as i32,
            is_italic: props.has("italic"),
            stretch: number("stretch", 100.0),
            is_monospaced: props.has("only-monospaced"),
        }
    }
}

// The window

/// Hears about the window of a dialog once it is there.
struct Begins {
    link: Arc<Link>,
    owner: Option<HWND>,
    title: String,
}

thread_local! {
    static BEGINS: RefCell<Option<Begins>> = const { RefCell::new(None) };
}

struct Window(HWND);

impl Shown for Window {
    /// It can't show anything else, see `can_become`.
    fn change(&self, _: Asked) {}

    fn close(&self) {
        // SAFETY: only a call. That is what its button for Cancel does.
        let _ = unsafe {
            PostMessageW(
                Some(self.0),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            )
        };
    }
}

unsafe extern "system" fn begin(window: HWND, message: u32, _: WPARAM, _: LPARAM) -> usize {
    if message == WM_INITDIALOG
        && let Some(begins) = BEGINS.take()
    {
        if !begins.title.is_empty() {
            window::set_title(window, &begins.title);
        }
        put_in_middle(window, begins.owner);
        attach(&begins.link, window, Rc::new(Window(window)));
        return 1;
    }
    0
}

/// Windows would have it in the corner of the owner.
fn put_in_middle(window: HWND, owner: Option<HWND>) {
    // SAFETY: only calls, with places for what they say
    unsafe {
        let monitor = MonitorFromWindow(owner.unwrap_or(window), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut own = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool()
            || GetWindowRect(window, &mut own).is_err()
        {
            return;
        }
        let all = info.rcWork;
        let mut of = RECT::default();
        if owner.is_none_or(|o| GetWindowRect(o, &mut of).is_err()) {
            of = all;
        }
        let middle = |[a, b]: [i32; 2], size: i32, [first, last]: [i32; 2]| {
            ((a + b - size) / 2).min(last - size).max(first)
        };
        let x = middle(
            [of.left, of.right],
            own.right - own.left,
            [all.left, all.right],
        );
        let y = middle(
            [of.top, of.bottom],
            own.bottom - own.top,
            [all.top, all.bottom],
        );
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE;
        let _ = SetWindowPos(window, None, x, y, 0, 0, flags);
    }
}

fn prepare(link: &Arc<Link>, owner: Option<HWND>, title: &str) {
    BEGINS.set(Some(Begins {
        link: link.clone(),
        owner,
        title: title.to_owned(),
    }));
}

// Colors

pub(super) fn show_color(color: &Color, owner: Option<HWND>, link: &Arc<Link>) -> Answer {
    prepare(link, owner, &color.title);
    let mut own = *OWN_COLORS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner.unwrap_or_default(),
        rgbResult: color.value,
        lpCustColors: own.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR | CC_ENABLEHOOK,
        lpfnHook: Some(begin),
        ..Default::default()
    };
    // SAFETY: all that it points to stays until it is done.
    let is_chosen = unsafe { ChooseColorW(&mut all) }.as_bool();
    *OWN_COLORS.lock().unwrap_or_else(PoisonError::into_inner) = own;
    match is_chosen {
        true => Answer::Picked(vec![("value", hex(all.rgbResult))]),
        false => Answer::Close,
    }
}

// Fonts

fn text_of(name: &[u16]) -> String {
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// The fonts of the system have no names of their own here.
fn real_family(said: &str) -> String {
    match said {
        "" => text_of(&message_font(96).lfFaceName),
        MONOSPACE => USUAL_MONOSPACE.to_owned(),
        _ => said.to_owned(),
    }
}

/// Dialogs of Windows have another name for each width and many weights of a family, and DirectWrite knows which ones belong to each other.
struct Names {
    fonts: IDWriteFontCollection,
    gdi: IDWriteGdiInterop,
}

impl Names {
    fn new() -> Result<Self> {
        // SAFETY: only calls
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            factory.GetSystemFontCollection(&mut fonts, false)?;
            Ok(Self {
                fonts: fonts.ok_or_else(windows::core::Error::empty)?,
                gdi: factory.GetGdiInterop()?,
            })
        }
    }

    /// What Windows calls the closest one, if there is such a family
    fn for_windows(&self, font: &Font) -> Option<LOGFONTW> {
        let name = wide(&real_family(&font.family));
        // From 1 to 9, and 5 is the usual one
        let widths = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
        let distance = |width: f64| (width - font.stretch).abs();
        let width = (0..widths.len())
            .min_by(|a, b| distance(widths[*a]).total_cmp(&distance(widths[*b])))
            .unwrap_or(4);
        let style = match font.is_italic {
            true => DWRITE_FONT_STYLE_ITALIC,
            false => DWRITE_FONT_STYLE_NORMAL,
        };
        // SAFETY: the name stays, and there are places for what is said.
        unsafe {
            let (mut index, mut is_there) = (0, false.into());
            let name = PCWSTR(name.as_ptr());
            self.fonts
                .FindFamilyName(name, &mut index, &mut is_there)
                .ok()?;
            if !is_there.as_bool() {
                return None;
            }
            let family = self.fonts.GetFontFamily(index).ok()?;
            let weight = DWRITE_FONT_WEIGHT(font.weight);
            let stretch = DWRITE_FONT_STRETCH(width as i32 + 1);
            let found = family.GetFirstMatchingFont(weight, stretch, style).ok()?;
            let (mut said, mut is_of_system) = (LOGFONTW::default(), false.into());
            self.gdi
                .ConvertFontToLOGFONT(&found, &mut said, &mut is_of_system)
                .ok()?;
            Some(said)
        }
    }

    /// The family, weight and width of what Windows has said
    fn of_windows(&self, font: &LOGFONTW) -> Option<(String, i32, f64)> {
        // SAFETY: only calls, with places for what they say
        unsafe {
            let found = self.gdi.CreateFontFromLOGFONT(font).ok()?;
            let names = found.GetFontFamily().ok()?.GetFamilyNames().ok()?;
            let (mut index, mut is_there) = (0, false.into());
            let english = windows::core::w!("en-us");
            let _ = names.FindLocaleName(english, &mut index, &mut is_there);
            let index = if is_there.as_bool() { index } else { 0 };
            let mut name = vec![0; names.GetStringLength(index).ok()? as usize + 1];
            names.GetString(index, &mut name).ok()?;
            let width = match found.GetStretch().0 {
                1 => 50.0,
                2 => 62.5,
                3 => 75.0,
                4 => 87.5,
                6 => 112.5,
                7 => 125.0,
                8 => 150.0,
                9 => 200.0,
                _ => 100.0,
            };
            Some((text_of(&name), found.GetWeight().0, width))
        }
    }
}

pub(super) fn show_font(font: &Font, owner: Option<HWND>, link: &Arc<Link>) -> Answer {
    prepare(link, owner, &font.title);
    let names = Names::new().ok();
    let known = names.as_ref().and_then(|n| n.for_windows(font));
    let mut said = known.unwrap_or_else(|| {
        let mut plain = LOGFONTW {
            lfWeight: font.weight,
            lfItalic: font.is_italic.into(),
            ..Default::default()
        };
        // There has to be a zero at the end.
        let name = real_family(&font.family);
        let letters = name.encode_utf16().take(plain.lfFaceName.len() - 1);
        for (to, letter) in plain.lfFaceName.iter_mut().zip(letters) {
            *to = letter;
        }
        plain
    });
    // SAFETY: it is given back.
    let dpi = unsafe {
        let screen = GetDC(None);
        let dpi = GetDeviceCaps(Some(screen), LOGPIXELSY);
        ReleaseDC(None, screen);
        dpi
    };
    said.lfHeight = -(font.size * f64::from(dpi) / 72.0).round() as i32;
    said.lfCharSet = DEFAULT_CHARSET;
    let mut flags = CF_SCREENFONTS
        | CF_INITTOLOGFONTSTRUCT
        | CF_FORCEFONTEXIST
        | CF_NOVERTFONTS
        | CF_NOSCRIPTSEL
        | CF_ENABLEHOOK;
    if font.is_monospaced {
        flags |= CF_FIXEDPITCHONLY;
    }
    let mut all = CHOOSEFONTW {
        lStructSize: size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: owner.unwrap_or_default(),
        lpLogFont: &mut said,
        Flags: flags,
        lpfnHook: Some(begin),
        ..Default::default()
    };
    // SAFETY: all that it points to stays until it is done.
    if !unsafe { ChooseFontW(&mut all) }.as_bool() {
        return Answer::Close;
    }
    let size = f64::from(all.iPointSize) / 10.0;
    let plain = || (text_of(&said.lfFaceName), said.lfWeight, 100.0);
    let known = names.as_ref().and_then(|n| n.of_windows(&said));
    let (family, weight, stretch) = known.unwrap_or_else(plain);
    // It may still be the one without a name, and only the size is another one.
    let same = [font.family.as_str(), "", MONOSPACE];
    let same = same.into_iter().find(|name| real_family(name) == family);
    let mut props = vec![
        ("family", same.map_or(family, str::to_owned)),
        ("size", size.to_string()),
        ("weight", weight.to_string()),
    ];
    if said.lfItalic != 0 {
        props.push(("italic", "true".to_owned()));
    }
    if stretch != 100.0 {
        props.push(("stretch", stretch.to_string()));
    }
    Answer::Picked(props)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_is_at_the_other_end() {
        let props = [("value".to_owned(), "#12345680".to_owned())];
        let color = Color::of(Props(&props.into()));
        assert_eq!(color.value, COLORREF(0x56_34_12));
        assert_eq!(hex(color.value), "#123456");
    }
}
