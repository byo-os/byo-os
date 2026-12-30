#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// In pixels, or 0
    pub width: u16,
    pub height: u16,
}
