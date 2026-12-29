//! The colors of text in lists, which themes decide about.

/// The class of the main text of something in a list, such as a name. The one for what is selected can be white, so it must
/// not be on anything else.
pub fn label(is_selected: bool) -> &'static str {
    match is_selected {
        true => "skin-list-label skin-list-label-selected",
        false => "skin-list-label",
    }
}

/// The same for what is fainter next to it or below it
pub fn detail(is_selected: bool) -> &'static str {
    match is_selected {
        true => "skin-list-detail-label skin-list-detail-label-selected",
        false => "skin-list-detail-label",
    }
}
