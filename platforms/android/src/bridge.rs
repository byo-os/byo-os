//! What Kotlin calls, and what it is told. See `org.byo.host.engine.Native`, which has the same functions.

use std::ffi::c_void;
use std::iter::zip;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::OnceLock;

use byo::pipes::Program;
use byo_engine::{Asking, Measured, Session, Widgets, asked, sized};
use jni::errors::Error;
use jni::objects::{GlobalRef, JByteArray, JByteBuffer, JClass, JFloatArray, JObject, JValue};
use jni::sys::{JNI_ERR, JNI_VERSION_1_6, jboolean, jbyteArray, jint, jlong, jobject, jstring};
use jni::{JNIEnv, JavaVM, NativeMethod};

use crate::{APP, App, log, start, with_engine};

/// Only the thread that loads the library finds classes of the app by their names.
static KOTLIN: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

/// What `JNI_OnLoad` of the generated library calls, and returns. `look` is `native` or `byo`.
pub fn loaded(
    vm: *mut c_void,
    session: &'static str,
    programs: &'static [(&'static str, Program)],
    look: &'static str,
) -> jint {
    if let Err(e) = log::start() {
        eprintln!("byo-host-android: no log: {e}");
    }
    let app = App {
        session,
        programs,
        look,
    };
    if APP.set(app).is_err() {
        return JNI_ERR;
    }
    // SAFETY: It is what the system has given to `JNI_OnLoad`.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    match vm.and_then(register) {
        Ok(()) => JNI_VERSION_1_6,
        Err(e) => {
            eprintln!("byo-host-android: {e}");
            JNI_ERR
        }
    }
}

fn register(vm: JavaVM) -> Result<(), Error> {
    let mut env = vm.attach_current_thread_permanently()?;
    let class = env.find_class("org/byo/host/engine/Native")?;
    let methods = [
        ("look", "()Ljava/lang/String;", look as *mut c_void),
        (
            "attach",
            "(Landroid/content/Context;)V",
            attach as *mut c_void,
        ),
        ("start", "([B[B[B)Z", begin as *mut c_void),
        ("update", "()[B", update as *mut c_void),
        ("input", "([B)Z", input as *mut c_void),
        ("next", "()J", next as *mut c_void),
        ("isOver", "()Z", is_over as *mut c_void),
        ("image", "(JLjava/nio/ByteBuffer;)Z", image as *mut c_void),
        ("font", "(J)Ljava/nio/ByteBuffer;", font as *mut c_void),
    ];
    let methods = methods.map(|(name, sig, fn_ptr)| NativeMethod {
        name: name.into(),
        sig: sig.into(),
        fn_ptr,
    });
    env.register_native_methods(&class, &methods)?;
    let class = env.new_global_ref(&class)?;
    let _ = KOTLIN.set((vm, class));
    Ok(())
}

/// Call something of Kotlin from any thread.
fn tell<T>(run: impl FnOnce(&mut JNIEnv, &JClass) -> Result<T, Error>) -> Option<T> {
    let (vm, class) = KOTLIN.get()?;
    let done = vm.attach_current_thread_permanently().and_then(|mut env| {
        // What it makes is gone afterwards, also in threads that never go back to Kotlin.
        let done = env.with_local_frame(8, |env| run(env, <&JClass>::from(class.as_obj())));
        // Nothing else may be called while there is an exception. This writes it to the log.
        if env.exception_check()? {
            env.exception_describe()?;
            env.exception_clear()?;
        }
        done
    });
    done.inspect_err(|e| eprintln!("byo-host-android: {e}"))
        .ok()
}

pub fn wake() {
    tell(|env, class| env.call_static_method(class, "wake", "()V", &[]).map(drop));
}

/// Everything has ended, with this code.
pub fn ended(code: i32) {
    let code = [JValue::Int(code)];
    tell(|env, class| {
        env.call_static_method(class, "ended", "(I)V", &code)
            .map(drop)
    });
}

/// Kotlin knows how large the controls are. The engine only asks during an update, which is on the main thread.
pub struct Sizes;

impl Widgets for Sizes {
    fn measure(&mut self, widget: &Asking) -> Measured {
        let text = asked(widget);
        let measured = tell(|env, class| {
            let text = env.byte_array_from_slice(text.as_bytes())?;
            let found =
                env.call_static_method(class, "measure", "([B)[F", &[JValue::from(&text)])?;
            let mut all = [0.0; 7];
            env.get_float_array_region(JFloatArray::from(found.l()?), 0, &mut all)?;
            Ok(all)
        });
        let none = [0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0];
        let [width, height, min, insets @ ..] = measured.unwrap_or(none);
        sized([width, height], (min >= 0.0).then_some(min), insets)
    }
}

/// Run what Kotlin has called, which must not panic into it.
fn guarded<T>(or: T, run: impl FnOnce() -> Result<T, Error>) -> T {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(done)) => done,
        Ok(Err(e)) => {
            eprintln!("byo-host-android: {e}");
            or
        }
        // Whoever panics has said why already.
        Err(_) => or,
    }
}

fn text(env: &JNIEnv, bytes: &JByteArray) -> Result<String, Error> {
    let bytes = env.convert_byte_array(bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

extern "system" fn look<'a>(env: JNIEnv<'a>, _: JClass<'a>) -> jstring {
    let look = APP.get().map_or("byo", |app| app.look);
    guarded(null_mut(), || Ok(env.new_string(look)?.into_raw()))
}

/// What plays sound asks for these, and panics without them.
extern "system" fn attach<'a>(env: JNIEnv<'a>, _: JClass<'a>, context: JObject<'a>) {
    static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();
    guarded((), || {
        let context = env.new_global_ref(&context)?;
        if CONTEXT.set(context).is_ok()
            && let (Some(context), Some((vm, _))) = (CONTEXT.get(), KOTLIN.get())
        {
            // SAFETY: Both stay for as long as the process does, and this happens once.
            unsafe {
                ndk_context::initialize_android_context(
                    vm.get_java_vm_pointer().cast(),
                    context.as_obj().as_raw().cast(),
                );
            }
        }
        Ok(())
    })
}

/// `arguments` have a zero between them.
extern "system" fn begin<'a>(
    env: JNIEnv<'a>,
    _: JClass<'a>,
    types: JByteArray<'a>,
    font: JByteArray<'a>,
    arguments: JByteArray<'a>,
) -> jboolean {
    let done = guarded(false, || {
        let arguments = text(&env, &arguments)?;
        let arguments = arguments.split('\0').filter(|a| !a.is_empty());
        let arguments = arguments.map(str::to_owned).collect();
        let started = start(&text(&env, &types)?, &text(&env, &font)?, arguments);
        Ok(started
            .inspect_err(|e| eprintln!("byo-host-android: {e}"))
            .is_ok())
    });
    jboolean::from(done)
}

/// The next frame, or null if the engine is broken
extern "system" fn update<'a>(env: JNIEnv<'a>, _: JClass<'a>) -> jbyteArray {
    guarded(null_mut(), || {
        match with_engine(Session::update).flatten() {
            Some(frame) => Ok(env.byte_array_from_slice(frame.as_bytes())?.into_raw()),
            None => Ok(null_mut()),
        }
    })
}

extern "system" fn input<'a>(env: JNIEnv<'a>, _: JClass<'a>, json: JByteArray<'a>) -> jboolean {
    let done = guarded(false, || {
        let json = text(&env, &json)?;
        Ok(with_engine(|e| e.input(&json)).unwrap_or(false))
    });
    jboolean::from(done)
}

extern "system" fn next<'a>(_: JNIEnv<'a>, _: JClass<'a>) -> jlong {
    with_engine(|e| e.next()).unwrap_or(-1)
}

extern "system" fn is_over<'a>(_: JNIEnv<'a>, _: JClass<'a>) -> jboolean {
    jboolean::from(with_engine(|e| e.is_over()).unwrap_or(false))
}

/// Write an image into a direct buffer that is as large as it is, and forget it. Bitmaps have their colors multiplied with the
/// alpha.
extern "system" fn image<'a>(
    env: JNIEnv<'a>,
    _: JClass<'a>,
    id: jlong,
    to: JByteBuffer<'a>,
) -> jboolean {
    let done = guarded(false, || {
        let at = env.get_direct_buffer_address(&to)?;
        let size = env.get_direct_buffer_capacity(&to)?;
        // SAFETY: Kotlin has just made it, and waits for us.
        let to = unsafe { std::slice::from_raw_parts_mut(at, size) };
        let id = id.cast_unsigned();
        let done = with_engine(|engine| {
            let Some(picture) = engine.image(id).filter(|p| p.pixels.len() == size) else {
                return false;
            };
            for (from, to) in zip(picture.pixels.as_chunks::<4>().0, to.as_chunks_mut::<4>().0) {
                let alpha = u16::from(from[3]);
                let times = |v: u8| ((u16::from(v) * alpha + 127) / 255) as u8;
                *to = [times(from[0]), times(from[1]), times(from[2]), from[3]];
            }
            engine.free_image(id);
            true
        });
        Ok(done.unwrap_or(false))
    });
    jboolean::from(done)
}

/// The file of a font. It stays where it is, as fonts are never given back.
extern "system" fn font<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, id: jlong) -> jobject {
    let found = with_engine(|engine| {
        let font = engine.font(id.cast_unsigned())?;
        let bytes = (*font.data).as_ref();
        Some((bytes.as_ptr().cast_mut(), bytes.len()))
    });
    let Some((at, size)) = found.flatten() else {
        return null_mut();
    };
    // SAFETY: See above. Nobody writes to it.
    guarded(null_mut(), || unsafe {
        Ok(env.new_direct_byte_buffer(at, size)?.into_raw())
    })
}
