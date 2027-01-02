//! What people have chosen in the settings of macOS, iOS and Windows, which don't give variables to apps. Elsewhere, those
//! say it all.

/// The languages that someone wants apps in, with the best first, such as `pt-BR`
#[cfg(target_vendor = "apple")]
pub fn languages() -> Vec<String> {
    let all = objc2_foundation::NSLocale::preferredLanguages();
    all.to_vec().iter().map(|l| l.to_string()).collect()
}

/// Where they are, for dates and numbers, such as `en_BR`
#[cfg(target_vendor = "apple")]
pub fn locale() -> Option<String> {
    let locale = objc2_foundation::NSLocale::currentLocale();
    Some(locale.localeIdentifier().to_string())
}

/// Whether clocks have 12 hours, if that isn't as usual there
#[cfg(target_vendor = "apple")]
pub fn has_12_hours() -> Option<bool> {
    use objc2_foundation::{NSUserDefaults, ns_string};
    let settings = NSUserDefaults::standardUserDefaults();
    if settings.boolForKey(ns_string!("AppleICUForce24HourTime")) {
        return Some(false);
    }
    let is_forced = settings.boolForKey(ns_string!("AppleICUForce12HourTime"));
    is_forced.then_some(true)
}

#[cfg(windows)]
pub fn languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows::core::PWSTR;

    let (mut count, mut length) = (0, 0);
    // SAFETY: Without a place for them, it only says how long they are, and `names` has as much space as it says.
    unsafe {
        let kind = MUI_LANGUAGE_NAME;
        if GetUserPreferredUILanguages(kind, &mut count, None, &mut length).is_err() {
            return Vec::new();
        }
        let mut names = vec![0_u16; length as usize];
        let place = Some(PWSTR(names.as_mut_ptr()));
        if GetUserPreferredUILanguages(kind, &mut count, place, &mut length).is_err() {
            return Vec::new();
        }
        let all = names.split(|c| *c == 0).filter(|n| !n.is_empty());
        all.map(String::from_utf16_lossy).collect()
    }
}

#[cfg(windows)]
pub fn locale() -> Option<String> {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;

    // That is the most there can be.
    let mut name = [0; 85];
    // SAFETY: It writes no more than there is space for.
    let length = unsafe { GetUserDefaultLocaleName(&mut name) };
    let name = &name[..usize::try_from(length).unwrap_or(0).saturating_sub(1)];
    (!name.is_empty()).then(|| String::from_utf16_lossy(name))
}

#[cfg(windows)]
pub fn has_12_hours() -> Option<bool> {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
    use windows::core::PCWSTR;

    let mut format = [0; 80];
    // SAFETY: It writes no more than there is space for. No name is the one of whoever is logged in.
    let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut format)) };
    let format = &format[..usize::try_from(length).unwrap_or(0)];
    (!format.is_empty()).then(|| format.contains(&u16::from(b'h')))
}

#[cfg(not(any(target_vendor = "apple", windows)))]
pub fn languages() -> Vec<String> {
    Vec::new()
}

#[cfg(not(any(target_vendor = "apple", windows)))]
pub fn locale() -> Option<String> {
    None
}

#[cfg(not(any(target_vendor = "apple", windows)))]
pub fn has_12_hours() -> Option<bool> {
    None
}
