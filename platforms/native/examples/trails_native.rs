#[path = "../../../examples/trails/mod.rs"]
mod trails;

#[unsafe(no_mangle)]
pub extern "C" fn byo_app_new() -> *mut byo_native::App {
    byo_native::App::create(|| {
        let mut guide = trails::App;
        byo_native::App::new(guide.start(), move |event| guide.update(event))
    })
}
