// The caps in programs without host operations, which nothing raises.
pub const fn items() -> usize {
    crate::values::MAX_ITEMS
}
pub const fn bytes() -> usize {
    crate::values::MAX_BYTES
}
pub const fn rendered() -> usize {
    crate::values::MAX_BYTES
}
pub const fn raised() -> bool {
    false
}
pub const fn poll() -> Result<(), &'static str> {
    Ok(())
}
pub const fn left() -> usize {
    usize::MAX
}
pub const fn fits(_: usize) -> Result<(), &'static str> {
    Ok(())
}
pub const fn need(_: usize) {}
pub const fn hold(_: usize) {}
pub const fn free(_: usize) {}
