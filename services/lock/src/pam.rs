//! PAM, which knows how people prove who they are on this computer.
//!
//! It is only loaded when it is needed, so that nothing else is to build this.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

use zeroize::Zeroize;

use crate::talk::Asker;
use byo_kit::tr;

const SUCCESS: c_int = 0;
const BUFFER_ERROR: c_int = 5;
const CONVERSATION_ERROR: c_int = 19;
const AUTH_ERROR: c_int = 7;
const USER_UNKNOWN: c_int = 10;
const MAX_TRIES: c_int = 11;
const NEW_PASSWORD: c_int = 12;

const PROMPT_SECRET: c_int = 1;
const PROMPT: c_int = 2;
const ERROR: c_int = 3;
const INFO: c_int = 4;

/// Whoever sits there, and that it is about a session that there is already
const REINITIALIZE: c_int = 0x8;
const MOST_MESSAGES: c_int = 32;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

type Converse =
    extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    converse: Converse,
    data: *mut c_void,
}

type Start = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const Conversation,
    *mut *mut c_void,
) -> c_int;
type Step = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Describe = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;

struct Pam {
    start: Start,
    authenticate: Step,
    account: Step,
    credentials: Step,
    end: Step,
    describe: Describe,
}

impl Pam {
    fn load() -> Option<Self> {
        // SAFETY: the names are strings that end with a zero, and what they stand for has had these types for
        // decades. The library is never closed.
        unsafe {
            let library = libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW);
            if library.is_null() {
                return None;
            }
            let find =
                |name: &CStr| Some(libc::dlsym(library, name.as_ptr())).filter(|f| !f.is_null());
            let step = |name| Some(std::mem::transmute::<*mut c_void, Step>(find(name)?));
            Some(Self {
                start: std::mem::transmute::<*mut c_void, Start>(find(c"pam_start")?),
                authenticate: step(c"pam_authenticate")?,
                account: step(c"pam_acct_mgmt")?,
                credentials: step(c"pam_setcred")?,
                end: step(c"pam_end")?,
                describe: std::mem::transmute::<*mut c_void, Describe>(find(c"pam_strerror")?),
            })
        }
    }
}

/// Which rules of PAM it is asked for. With one that isn't there, nobody would be let in.
fn service() -> Option<&'static CStr> {
    let is_there = |name: &CStr| {
        let folders = ["/etc/pam.d", "/usr/lib/pam.d", "/usr/share/pam.d"];
        name.to_str()
            .is_ok_and(|name| folders.iter().any(|f| Path::new(f).join(name).exists()))
    };
    [c"byo-lock", c"system-local-login", c"login", c"system-auth"]
        .into_iter()
        .find(|s| is_there(s))
}

/// Whether one could get back in at all
pub fn is_there() -> bool {
    service().is_some() && Pam::load().is_some()
}

extern "C" fn converse(
    count: c_int,
    messages: *const *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    if !(1..=MOST_MESSAGES).contains(&count) || messages.is_null() || responses.is_null() {
        return CONVERSATION_ERROR;
    }
    // SAFETY: PAM gives as many messages as it says, and `data` is the asker, which lives longer than this. It frees
    // the responses and their texts with `free`, so they have to come from `calloc` and `strdup`.
    unsafe {
        let asker = &*data.cast::<Asker>();
        let all = libc::calloc(count as usize, size_of::<Response>()).cast::<Response>();
        if all.is_null() {
            return BUFFER_ERROR;
        }
        let give_up = |upto: usize| {
            for i in 0..upto {
                let text = (*all.add(i)).text;
                if !text.is_null() {
                    std::slice::from_raw_parts_mut(text, libc::strlen(text)).zeroize();
                    libc::free(text.cast());
                }
            }
            libc::free(all.cast());
            CONVERSATION_ERROR
        };
        for i in 0..count as usize {
            let message = &**messages.add(i);
            let text = match message.text.is_null() {
                true => String::new(),
                false => CStr::from_ptr(message.text).to_string_lossy().into_owned(),
            };
            match message.style {
                PROMPT | PROMPT_SECRET => {
                    let Some(mut answer) = asker.ask(&text, message.style == PROMPT_SECRET) else {
                        return give_up(i);
                    };
                    let Ok(answer) = CString::new(std::mem::take(&mut *answer)) else {
                        return give_up(i);
                    };
                    (*all.add(i)).text = libc::strdup(answer.as_ptr());
                    answer.into_bytes().zeroize();
                }
                ERROR | INFO => asker.tell(&text, message.style == ERROR),
                _ => return give_up(i),
            }
        }
        *responses = all;
    }
    SUCCESS
}

/// Whether whoever answers is that user of this computer
pub fn check(user: &str, asker: &Asker) -> Result<(), String> {
    let (Some(pam), Some(service)) = (Pam::load(), service()) else {
        return Err(tr!("Passwords can’t be checked on this computer").into());
    };
    let user = CString::new(user).map_err(|e| e.to_string())?;
    let conversation = Conversation {
        converse,
        data: std::ptr::from_ref(asker).cast_mut().cast(),
    };
    let mut handle = std::ptr::null_mut();
    // SAFETY: all of these live until `end`, and nothing uses the handle after it.
    unsafe {
        let mut result = (pam.start)(
            service.as_ptr(),
            user.as_ptr(),
            &raw const conversation,
            &raw mut handle,
        );
        if result != SUCCESS {
            return Err(tr!(
                "Passwords can’t be checked on this computer ({result})",
                result
            ));
        }
        for step in [pam.authenticate, pam.account] {
            if result == SUCCESS {
                result = step(handle, 0);
            }
        }
        // It is them, even if the password should be changed.
        let is_them = matches!(result, SUCCESS | NEW_PASSWORD);
        let answer = match result {
            _ if is_them => {
                // Tickets of networks and so on. Whether that works is another matter.
                (pam.credentials)(handle, REINITIALIZE);
                Ok(())
            }
            AUTH_ERROR | USER_UNKNOWN => Err(String::new()),
            MAX_TRIES => Err(tr!("Too many attempts. Try again later.").into()),
            _ => {
                let text = (pam.describe)(handle, result);
                match text.is_null() {
                    true => Err(tr!("Authentication failed ({result})", result)),
                    false => Err(CStr::from_ptr(text).to_string_lossy().into_owned()),
                }
            }
        };
        (pam.end)(handle, result);
        answer
    }
}
