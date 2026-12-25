//! Which windows belong to which apps.

/// How well what a window says as its `app-id` fits an app: the less, the better. Some spell their
/// name differently. `object` is the ID of the `application` object.
pub fn rank(window: &str, app_id: &str, object: &str) -> Option<u8> {
    let object = object.rsplit(':').next().unwrap_or(object);
    let last = app_id.rsplit('.').next().unwrap_or(app_id);
    if window.is_empty() {
        None
    } else if window.eq_ignore_ascii_case(app_id) {
        Some(0)
    } else if window.eq_ignore_ascii_case(object) {
        Some(1)
    } else if window.eq_ignore_ascii_case(last) {
        Some(2)
    } else {
        None
    }
}
