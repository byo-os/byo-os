//! Security keys, such as YubiKeys: small devices with a secret that never leaves them, which prove that they are there once someone
//! touches them (FIDO2, or U2F for older ones). [libfido2](https://developers.yubico.com/libfido2/) talks to them.
//!
//! It is only loaded when it is needed, as PAM is, so that nothing else is to build this.

use byo_kit::tr;
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_uchar, c_void};
use std::ptr::null;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use byo_kit::{plain, random};

use crate::readers::{Read, Reader, Tell};
use crate::talk::Secret;
use crate::ways::Key;

/// Who wants to know. Keys only answer with what they have made for the same name.
const FOR: &CStr = c"byo-lock";

const OK: c_int = 0;
const IS_KNOWN: c_int = 0x19;
const NO_CREDENTIALS: c_int = 0x2e;
const WRONG_PIN: c_int = 0x31;
const PIN_BLOCKED: c_int = 0x32;
const PIN_NEEDS_POWER: c_int = 0x34;
const PIN_REQUIRED: c_int = 0x36;
/// Nobody has touched it in time.
const TIMEOUTS: [c_int; 3] = [0x05, 0x2f, 0x3a];
const CANCELLED: c_int = 0x2d;

/// Older keys only say this if they know us, unless someone touches them.
const TOUCH_REQUIRED: c_int = -8;

/// The kind of signature that all keys have
const ES256: c_int = -7;
const NO: c_int = 1;
const YES: c_int = 2;

/// More than that, nobody has plugged in.
const MOST: usize = 16;
/// How often to look for new ones
const LOOK: Duration = Duration::from_millis(700);
/// How long a key waits to be touched, in milliseconds
const PATIENCE: c_int = 30_000;

type Opaque = *mut c_void;

/// The functions of the library that we need, with the types from its `fido.h`
macro_rules! functions {
    ($($name:ident: $symbol:literal ($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Library {
            $($name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
        }

        impl Library {
            fn load() -> Option<Self> {
                let names = [c"libfido2.so.1", c"libfido2.1.dylib"];
                // SAFETY: the names are strings that end with a zero, and the types are those of its header, which stay the same as
                // long as the number in its name does. The library is never closed.
                unsafe {
                    let library = names
                        .iter()
                        .map(|n| libc::dlopen(n.as_ptr(), libc::RTLD_NOW))
                        .find(|l| !l.is_null())?;
                    let library = Self {
                        $($name: {
                            let found = libc::dlsym(library, $symbol.as_ptr());
                            if found.is_null() {
                                return None;
                            }
                            std::mem::transmute::<
                                *mut c_void,
                                unsafe extern "C" fn($($argument),*) $(-> $result)?,
                            >(found)
                        },)*
                    };
                    (library.init)(0);
                    Some(library)
                }
            }
        }
    };
}

functions! {
    init: c"fido_init"(c_int);
    describe: c"fido_strerr"(c_int) -> *const c_char;

    infos_new: c"fido_dev_info_new"(usize) -> Opaque;
    infos_free: c"fido_dev_info_free"(*mut Opaque, usize);
    infos_fill: c"fido_dev_info_manifest"(Opaque, usize, *mut usize) -> c_int;
    info_at: c"fido_dev_info_ptr"(Opaque, usize) -> Opaque;
    info_path: c"fido_dev_info_path"(Opaque) -> *const c_char;
    info_maker: c"fido_dev_info_manufacturer_string"(Opaque) -> *const c_char;
    info_product: c"fido_dev_info_product_string"(Opaque) -> *const c_char;

    device_new: c"fido_dev_new"() -> Opaque;
    device_free: c"fido_dev_free"(*mut Opaque);
    device_open: c"fido_dev_open"(Opaque, *const c_char) -> c_int;
    device_close: c"fido_dev_close"(Opaque) -> c_int;
    device_cancel: c"fido_dev_cancel"(Opaque) -> c_int;
    device_patience: c"fido_dev_set_timeout"(Opaque, c_int) -> c_int;
    device_make: c"fido_dev_make_cred"(Opaque, Opaque, *const c_char) -> c_int;
    device_prove: c"fido_dev_get_assert"(Opaque, Opaque, *const c_char) -> c_int;

    made_new: c"fido_cred_new"() -> Opaque;
    made_free: c"fido_cred_free"(*mut Opaque);
    made_set_type: c"fido_cred_set_type"(Opaque, c_int) -> c_int;
    made_set_challenge: c"fido_cred_set_clientdata_hash"(Opaque, *const c_uchar, usize) -> c_int;
    made_set_for: c"fido_cred_set_rp"(Opaque, *const c_char, *const c_char) -> c_int;
    made_set_user: c"fido_cred_set_user"(Opaque, *const c_uchar, usize, *const c_char, *const c_char, *const c_char) -> c_int;
    made_exclude: c"fido_cred_exclude"(Opaque, *const c_uchar, usize) -> c_int;
    made_id: c"fido_cred_id_ptr"(Opaque) -> *const c_uchar;
    made_id_length: c"fido_cred_id_len"(Opaque) -> usize;
    made_public: c"fido_cred_pubkey_ptr"(Opaque) -> *const c_uchar;
    made_public_length: c"fido_cred_pubkey_len"(Opaque) -> usize;

    proof_new: c"fido_assert_new"() -> Opaque;
    proof_free: c"fido_assert_free"(*mut Opaque);
    proof_set_challenge: c"fido_assert_set_clientdata_hash"(Opaque, *const c_uchar, usize) -> c_int;
    proof_set_for: c"fido_assert_set_rp"(Opaque, *const c_char) -> c_int;
    proof_set_touch: c"fido_assert_set_up"(Opaque, c_int) -> c_int;
    proof_allow: c"fido_assert_allow_cred"(Opaque, *const c_uchar, usize) -> c_int;
    proof_count: c"fido_assert_count"(Opaque) -> usize;
    proof_id: c"fido_assert_id_ptr"(Opaque, usize) -> *const c_uchar;
    proof_id_length: c"fido_assert_id_len"(Opaque, usize) -> usize;
    proof_check: c"fido_assert_verify"(Opaque, usize, c_int, *const c_void) -> c_int;

    public_new: c"es256_pk_new"() -> Opaque;
    public_free: c"es256_pk_free"(*mut Opaque);
    public_read: c"es256_pk_from_ptr"(Opaque, *const c_void, usize) -> c_int;
}

/// `None` if it isn't installed. It can be later, so that isn't remembered.
fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    if LIBRARY.get().is_none() {
        let _ = LIBRARY.set(Library::load()?);
    }
    LIBRARY.get()
}

/// Whether keys can be used at all
pub fn is_there() -> bool {
    library().is_some()
}

/// Something of the library, which is freed in the end
struct Owned {
    it: Opaque,
    free: unsafe extern "C" fn(*mut Opaque),
}

impl Owned {
    fn new(
        new: unsafe extern "C" fn() -> Opaque,
        free: unsafe extern "C" fn(*mut Opaque),
    ) -> Result<Self, c_int> {
        // SAFETY: it has no arguments.
        let it = unsafe { new() };
        match it.is_null() {
            true => Err(-9),
            false => Ok(Self { it, free }),
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: it is from the function that belongs to this one, and nobody has freed it.
        unsafe { (self.free)(&raw mut self.it) };
    }
}

fn is_fine(result: c_int) -> Result<(), c_int> {
    if result == OK { Ok(()) } else { Err(result) }
}

/// A device that is plugged in
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Plugged {
    path: CString,
    name: String,
}

fn text(from: *const c_char) -> String {
    match from.is_null() {
        true => String::new(),
        // SAFETY: the library has strings that end with a zero.
        false => plain::line(&unsafe { CStr::from_ptr(from) }.to_string_lossy(), 80),
    }
}

fn plugged(library: &Library) -> Vec<Plugged> {
    // SAFETY: there is space for as many as it may fill in, and all of them are read before they are freed.
    unsafe {
        let mut infos = (library.infos_new)(MOST);
        if infos.is_null() {
            return Vec::new();
        }
        let mut count = 0;
        let result = (library.infos_fill)(infos, MOST, &raw mut count);
        let count = if result == OK { count.min(MOST) } else { 0 };
        let all = (0..count).filter_map(|i| {
            let info = (library.info_at)(infos, i);
            let path = (library.info_path)(info);
            if path.is_null() {
                return None;
            }
            let (maker, product) = (
                text((library.info_maker)(info)),
                text((library.info_product)(info)),
            );
            Some(Plugged {
                path: CStr::from_ptr(path).to_owned(),
                name: called(&maker, &product),
            })
        });
        let all = all.collect();
        (library.infos_free)(&raw mut infos, MOST);
        all
    }
}

/// “YubiKey FIDO+CCID” of “Yubico” is a name already, and “FIDO2 Key” of “Nitrokey” isn't.
fn called(maker: &str, product: &str) -> String {
    let (maker, product) = (maker.trim(), product.trim());
    let product = product.split(" OTP").next().unwrap_or(product);
    let product = product.split(" FIDO+").next().unwrap_or(product).trim();
    let name = match (maker, product) {
        // Translators: A small device to log in with, such as a YubiKey
        ("", "") => tr!("Security key").to_owned(),
        ("", name) | (name, "") => name.to_owned(),
        (maker, product) => {
            let start: String = maker.chars().take(4).collect();
            match product.to_lowercase().contains(&start.to_lowercase()) {
                true => product.to_owned(),
                false => format!("{maker} {product}"),
            }
        }
    };
    name.chars().take(60).collect()
}

/// What can end it from another thread
#[derive(Default)]
struct Stop(Mutex<State>);

#[derive(Default)]
struct State {
    is_over: bool,
    /// The address of the device that waits for someone
    device: Option<usize>,
}

impl Stop {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_over(&self) -> bool {
        self.lock().is_over
    }

    fn stop(&self, library: &Library) {
        let mut state = self.lock();
        state.is_over = true;
        if let Some(device) = state.device {
            // It sends one message to the key, which then ends what it does. Browsers do that from other threads, too.
            // SAFETY: a device is only closed after it was taken out of here, which needs the lock that this has.
            unsafe { (library.device_cancel)(device as Opaque) };
        }
    }
}

/// A device that is open, which can be told to stop
struct Device<'a> {
    library: &'a Library,
    owned: Owned,
    stop: &'a Stop,
}

impl<'a> Device<'a> {
    fn open(library: &'a Library, path: &CStr, stop: &'a Stop) -> Result<Self, c_int> {
        let owned = Owned::new(library.device_new, library.device_free)?;
        // SAFETY: the device is there, and the path ends with a zero.
        is_fine(unsafe { (library.device_open)(owned.it, path.as_ptr()) })?;
        Self::opened(library, owned, stop)
    }

    fn opened(library: &'a Library, owned: Owned, stop: &'a Stop) -> Result<Self, c_int> {
        let device = Self {
            library,
            owned,
            stop,
        };
        // SAFETY: it was opened above.
        unsafe { (library.device_patience)(device.owned.it, PATIENCE) };
        let mut state = stop.lock();
        if state.is_over {
            drop(state);
            return Err(CANCELLED);
        }
        state.device = Some(device.owned.it as usize);
        drop(state);
        Ok(device)
    }

    /// Have it make a secret for us. It waits until someone touches it.
    fn make(&self, known: &[Key], pin: Option<&CStr>) -> Result<(Vec<u8>, Vec<u8>), c_int> {
        let l = self.library;
        let made = Owned::new(l.made_new, l.made_free)?;
        let (challenge, user) = (random::bytes::<32>(), random::bytes::<32>());
        // SAFETY: all of these live until the end of this, and have the lengths that are said.
        unsafe {
            is_fine((l.made_set_type)(made.it, ES256))?;
            is_fine((l.made_set_challenge)(
                made.it,
                challenge.as_ptr(),
                challenge.len(),
            ))?;
            is_fine((l.made_set_for)(
                made.it,
                FOR.as_ptr(),
                c"Lock Screen".as_ptr(),
            ))?;
            let name = c"unlock".as_ptr();
            let set_user = l.made_set_user;
            is_fine(set_user(
                made.it,
                user.as_ptr(),
                user.len(),
                name,
                name,
                null(),
            ))?;
            for key in known {
                is_fine((l.made_exclude)(made.it, key.id.as_ptr(), key.id.len()))?;
            }
            let pin = pin.map_or(null(), CStr::as_ptr);
            is_fine((l.device_make)(self.owned.it, made.it, pin))?;
            let copy = |from: *const c_uchar, length: usize| match from.is_null() || length == 0 {
                true => Err(-9),
                false => Ok(std::slice::from_raw_parts(from, length).to_vec()),
            };
            let id = copy((l.made_id)(made.it), (l.made_id_length)(made.it))?;
            let public = copy((l.made_public)(made.it), (l.made_public_length)(made.it))?;
            Ok((id, public))
        }
    }

    /// Have it sign something new with one of these. Without `is_touched`, it only says whether it knows one.
    fn prove(&self, keys: &[Key], is_touched: bool) -> Result<(), c_int> {
        let l = self.library;
        let proof = Owned::new(l.proof_new, l.proof_free)?;
        let challenge = random::bytes::<32>();
        // SAFETY: as above
        unsafe {
            is_fine((l.proof_set_challenge)(
                proof.it,
                challenge.as_ptr(),
                challenge.len(),
            ))?;
            is_fine((l.proof_set_for)(proof.it, FOR.as_ptr()))?;
            is_fine((l.proof_set_touch)(
                proof.it,
                if is_touched { YES } else { NO },
            ))?;
            for key in keys {
                is_fine((l.proof_allow)(proof.it, key.id.as_ptr(), key.id.len()))?;
            }
            is_fine((l.device_prove)(self.owned.it, proof.it, null()))?;
            if (l.proof_count)(proof.it) != 1 {
                return Err(-6);
            }
            if !is_touched {
                return Ok(());
            }
            let (id, length) = ((l.proof_id)(proof.it, 0), (l.proof_id_length)(proof.it, 0));
            // If there is only one that it could be, it may leave that out.
            let key = match id.is_null() || length == 0 {
                true if keys.len() == 1 => &keys[0],
                true => return Err(-6),
                false => {
                    let id = std::slice::from_raw_parts(id, length);
                    keys.iter().find(|k| k.id == id).ok_or(-6)?
                }
            };
            let public = Owned::new(l.public_new, l.public_free)?;
            let bytes = &key.public;
            is_fine((l.public_read)(
                public.it,
                bytes.as_ptr().cast(),
                bytes.len(),
            ))?;
            // That it signed this, for us, and that someone has touched it
            is_fine((l.proof_check)(proof.it, 0, ES256, public.it))
        }
    }
}

impl Drop for Device<'_> {
    fn drop(&mut self) {
        self.stop.lock().device = None;
        // SAFETY: it is open, and nobody can cancel it any more.
        unsafe { (self.library.device_close)(self.owned.it) };
    }
}

/// Wait for someone to touch one of these. `None` without the library
pub fn wait(keys: Vec<Key>, tell: Tell) -> Option<Reader> {
    let library = library()?;
    let stop = Arc::new(Stop::default());
    let reader = Reader::new({
        let stop = stop.clone();
        move || stop.stop(library)
    });
    std::thread::spawn(move || {
        // Those that don't know us
        let mut strangers = HashSet::new();
        while !stop.is_over() {
            let there = plugged(library);
            strangers.retain(|s| there.contains(s));
            for one in there {
                if strangers.contains(&one) || stop.is_over() {
                    continue;
                }
                let run = || {
                    let device = Device::open(library, &one.path, &stop)?;
                    // Only the right one should blink.
                    match device.prove(&keys, false) {
                        Ok(()) | Err(TOUCH_REQUIRED) => {}
                        Err(e) => return Err(e),
                    }
                    tell(Read::Waits);
                    device.prove(&keys, true)
                };
                match run() {
                    Ok(()) => return tell(Read::Right),
                    Err(CANCELLED) => {}
                    Err(e) if TIMEOUTS.contains(&e) => {}
                    Err(e) => {
                        if e != NO_CREDENTIALS {
                            tracing::info!("{}: {}", one.name, described(library, e));
                        }
                        strangers.insert(one);
                    }
                }
            }
            std::thread::sleep(LOOK);
        }
    });
    Some(reader)
}

fn described(library: &Library, error: c_int) -> String {
    // SAFETY: it takes any number.
    text(unsafe { (library.describe)(error) })
}

/// Make the key known that is plugged in next, or is already.
pub fn add(known: Vec<Key>, pin: Option<Secret>, tell: Tell) -> Option<Reader> {
    let library = library()?;
    let stop = Arc::new(Stop::default());
    let reader = Reader::new({
        let stop = stop.clone();
        move || stop.stop(library)
    });
    std::thread::spawn(move || {
        let pin = pin.and_then(|p| CString::new(p.as_bytes()).ok());
        let mut was_there = false;
        while !stop.is_over() {
            let there = plugged(library);
            if there.len() > 1 {
                return tell(Read::Ended(
                    tr!("Connect only the security key that you want to add.").into(),
                ));
            }
            let Some(one) = there.into_iter().next() else {
                was_there = false;
                std::thread::sleep(LOOK);
                continue;
            };
            if !was_there {
                was_there = true;
                tell(Read::Waits);
            }
            let made = Device::open(library, &one.path, &stop)
                .and_then(|device| device.make(&known, pin.as_deref()));
            let error = match made {
                Ok((id, public)) => {
                    let name = one.name;
                    return tell(Read::Key(Key { name, id, public }));
                }
                Err(CANCELLED) => continue,
                Err(e) if TIMEOUTS.contains(&e) => continue,
                Err(e) => e,
            };
            return tell(match error {
                PIN_REQUIRED => Read::NeedsPin(false),
                WRONG_PIN => Read::NeedsPin(true),
                error => Read::Ended(match error {
                    IS_KNOWN => tr!("This security key was added already.").into(),
                    PIN_BLOCKED => tr!("This security key is blocked, as its PIN was wrong too often.").into(),
                    PIN_NEEDS_POWER => tr!("The PIN was wrong too often. Disconnect the security key, then connect it again.").into(),
                    error => {
                        tracing::warn!("can't add {}: {}", one.name, described(library, error));
                        tr!("The security key doesn’t work.").into()
                    }
                }),
            });
        }
    });
    Some(reader)
}

#[cfg(test)]
mod tests;
