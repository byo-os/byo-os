//! Which windows belong to which apps.

use byo::tree::{ObjectState, PropValue};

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

/// The `application` that a `window-info` belongs to
pub fn find<'a>(
    apps: impl IntoIterator<Item = &'a ObjectState>,
    window: &ObjectState,
) -> Option<&'a ObjectState> {
    let text = |object: &'a ObjectState, name| match object.props.get(name) {
        Some(PropValue::Str(value)) => &**value,
        _ => "",
    };
    let of_window = |name| match window.props.get(name) {
        Some(PropValue::Str(value)) => &**value,
        _ => "",
    };
    let (id, window) = (of_window("app-id"), of_window("window"));
    let ranked = apps.into_iter().filter_map(|app| {
        // Some windows don't say it, but `byo-apps` knows who has started them.
        let is_listed = || text(app, "windows").split(' ').any(|w| w == window);
        let rank = rank(id, text(app, "app-id"), &app.id);
        let rank = rank.or_else(|| (!window.is_empty() && is_listed()).then_some(u8::MAX))?;
        Some(((rank, app.props.contains_key("hidden"), &app.id), app))
    });
    ranked.min_by_key(|(key, _)| *key).map(|(_, app)| app)
}
