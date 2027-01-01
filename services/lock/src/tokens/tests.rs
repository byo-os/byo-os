//! A security key in software, which the real library talks to. There is no USB in between, and nobody has to touch it.

use std::sync::atomic::{AtomicBool, Ordering};

use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use sha2::{Digest as _, Sha256};

use super::*;

const ID: [u8; 16] = *b"this is the key!";

/// What it has heard, and will say next
static ANSWER: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// It says that someone has touched it, and signs what it was asked to sign.
static IS_TOUCHED: AtomicBool = AtomicBool::new(true);
static IS_HONEST: AtomicBool = AtomicBool::new(true);

fn secret() -> SigningKey {
    SigningKey::from_slice(&[7; 32]).unwrap()
}

fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

fn bytes(of: &[u8]) -> Vec<u8> {
    let mut all = match of.len() {
        n @ ..24 => vec![0x40 + n as u8],
        n => vec![0x58, n as u8],
    };
    all.extend(of);
    all
}

fn about(name: &[u8], flags: u8) -> Vec<u8> {
    let mut all = Sha256::digest(name).to_vec();
    all.push(flags);
    all.extend([0, 0, 0, 1]);
    all
}

/// The answer to a command of CTAP 2, as in its specification
fn answer(ask: &[u8]) -> Vec<u8> {
    let name = FOR.to_bytes();
    let knows = has(ask, &ID);
    let hash = |before: &[u8]| {
        let at = ask.windows(before.len()).position(|w| w == before);
        let at = at.expect("there is a hash") + before.len();
        ask[at..at + 32].to_vec()
    };
    let mut all = vec![0];
    match ask[0] {
        // What it can do: the version, and its model
        4 => {
            all.extend(b"\xa2\x01\x81\x68FIDO_2_0\x03\x50");
            all.extend([0; 16]);
        }
        1 if knows => return vec![IS_KNOWN as u8],
        1 => {
            let public = secret().verifying_key().to_sec1_point(false);
            let mut data = about(name, 0x41);
            data.extend([0; 16]);
            data.extend([0, 16]);
            data.extend(ID);
            data.extend(b"\xa5\x01\x02\x03\x26\x20\x01\x21");
            data.extend(bytes(public.x().unwrap()));
            data.push(0x22);
            data.extend(bytes(public.y().unwrap()));
            all.extend(b"\xa3\x01\x64none\x02");
            all.extend(bytes(&data));
            all.extend(b"\x03\xa0");
        }
        2 if !knows || !has(ask, name) => return vec![NO_CREDENTIALS as u8],
        2 => {
            let is_asked = !has(ask, b"\x62up\xf4");
            let is_touched = is_asked && IS_TOUCHED.load(Ordering::Relaxed);
            let data = about(name, u8::from(is_touched));
            let mut signed = data.clone();
            match IS_HONEST.load(Ordering::Relaxed) {
                true => signed.extend(hash(b"\x02\x58\x20")),
                // Something that it was asked to sign before
                false => signed.extend([1; 32]),
            }
            let signature: Signature = secret().sign(&signed);
            all.extend(b"\xa3\x01\xa2\x62id");
            all.extend(bytes(&ID));
            all.extend(b"\x64type\x6apublic-key\x02");
            all.extend(bytes(&data));
            all.push(3);
            all.extend(bytes(signature.to_der().as_bytes()));
        }
        other => panic!("nobody asks for {other}"),
    }
    all
}

extern "C" fn open(_: *const c_char) -> Opaque {
    std::ptr::dangling_mut::<u8>().cast()
}

extern "C" fn close(_: Opaque) {}

extern "C" fn nothing(_: Opaque, _: *mut c_uchar, _: usize, _: c_int) -> c_int {
    -1
}

extern "C" fn nowhere(_: Opaque, _: *const c_uchar, _: usize) -> c_int {
    -1
}

extern "C" fn send(_: Opaque, command: u8, from: *const c_uchar, length: usize) -> c_int {
    // SAFETY: the library says how long it is.
    let ask = match length {
        0 => &[],
        length => unsafe { std::slice::from_raw_parts(from, length) },
    };
    *ANSWER.lock().unwrap() = match command {
        // The same number, a channel, and that it knows CTAP 2
        6 => [ask, &[0, 0, 0, 1, 2, 1, 0, 0, 4]].concat(),
        0x10 => answer(ask),
        _ => Vec::new(),
    };
    0
}

extern "C" fn receive(_: Opaque, _: u8, to: *mut c_uchar, length: usize, _: c_int) -> c_int {
    let answer = std::mem::take(&mut *ANSWER.lock().unwrap());
    assert!(answer.len() <= length);
    // SAFETY: there is enough space for it.
    unsafe { std::ptr::copy_nonoverlapping(answer.as_ptr(), to, answer.len()) };
    answer.len() as c_int
}

#[repr(C)]
struct Files {
    open: extern "C" fn(*const c_char) -> Opaque,
    close: extern "C" fn(Opaque),
    read: extern "C" fn(Opaque, *mut c_uchar, usize, c_int) -> c_int,
    write: extern "C" fn(Opaque, *const c_uchar, usize) -> c_int,
}

#[repr(C)]
struct Transport {
    receive: extern "C" fn(Opaque, u8, *mut c_uchar, usize, c_int) -> c_int,
    send: extern "C" fn(Opaque, u8, *const c_uchar, usize) -> c_int,
}

fn connect<'a>(library: &'a Library, stop: &'a Stop) -> Device<'a> {
    type Set<T> = unsafe extern "C" fn(Opaque, *const T) -> c_int;
    let owned = Owned::new(library.device_new, library.device_free).unwrap();
    let files = Files {
        open,
        close,
        read: nothing,
        write: nowhere,
    };
    let transport = Transport { receive, send };
    // SAFETY: these are in the library, which is there already, with the types of its header.
    unsafe {
        let find = |name: &CStr| {
            let found = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
            if found.is_null() {
                let library = libc::dlopen(c"libfido2.so.1".as_ptr(), libc::RTLD_NOW);
                return libc::dlsym(library, name.as_ptr());
            }
            found
        };
        let set: Set<Files> = std::mem::transmute(find(c"fido_dev_set_io_functions"));
        assert_eq!(set(owned.it, &raw const files), OK);
        let set: Set<Transport> = std::mem::transmute(find(c"fido_dev_set_transport_functions"));
        assert_eq!(set(owned.it, &raw const transport), OK);
        assert_eq!((library.device_open)(owned.it, c"soft".as_ptr()), OK);
    }
    Device::opened(library, owned, stop).unwrap()
}

/// All in one, as there is only one key.
#[test]
fn a_key_proves_that_it_is_there() {
    let Some(library) = library() else {
        // CI has it.
        assert!(std::env::var_os("CI").is_none(), "libfido2 is missing");
        eprintln!("skipped, as libfido2 isn't installed");
        return;
    };
    let stop = Stop::default();
    let device = connect(library, &stop);
    let (id, public) = device.make(&[], None).unwrap();
    assert_eq!((&*id, public.len()), (&ID[..], 64));
    let key = Key {
        name: "Soft".into(),
        id,
        public,
    };
    assert_eq!(device.make(std::slice::from_ref(&key), None), Err(IS_KNOWN));

    let stranger = Key {
        id: b"another one".to_vec(),
        ..key.clone()
    };
    let both = [stranger.clone(), key.clone()];
    assert_eq!(device.prove(&both, false), Ok(()));
    assert_eq!(device.prove(&both, true), Ok(()));
    assert_eq!(
        device.prove(std::slice::from_ref(&stranger), false),
        Err(NO_CREDENTIALS)
    );
    // The key is another one than it says.
    let other = Key {
        public: SigningKey::from_slice(&[8; 32])
            .unwrap()
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()[1..]
            .to_vec(),
        ..key.clone()
    };
    assert!(device.prove(&[other], true).is_err());
    // Nobody has touched it.
    IS_TOUCHED.store(false, Ordering::Relaxed);
    assert!(device.prove(&both, true).is_err());
    IS_TOUCHED.store(true, Ordering::Relaxed);
    // It sends what it has signed some other time.
    IS_HONEST.store(false, Ordering::Relaxed);
    assert!(device.prove(&both, true).is_err());
    IS_HONEST.store(true, Ordering::Relaxed);
    assert_eq!(device.prove(&both, true), Ok(()));

    drop(device);
    stop.stop(library);
    let owned = Owned::new(library.device_new, library.device_free).unwrap();
    assert!(
        matches!(Device::opened(library, owned, &stop), Err(CANCELLED)),
        "nobody waits for it any more"
    );
}

#[test]
fn names_of_keys() {
    let all = [
        (("Yubico", "YubiKey OTP+FIDO+CCID"), "YubiKey"),
        (("Yubico", "YubiKey FIDO+CCID"), "YubiKey"),
        (("Nitrokey", "Nitrokey 3"), "Nitrokey 3"),
        (("SoloKeys", "Solo 2"), "Solo 2"),
        (("Feitian", "FIDO2 Key"), "Feitian FIDO2 Key"),
        (("", ""), "Security key"),
    ];
    for ((maker, product), name) in all {
        assert_eq!(called(maker, product), name);
    }
}
