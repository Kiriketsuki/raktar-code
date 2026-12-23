//! Origin of one error window of spec 08 B5, E3 and the running app error text.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorOrigin {
    Startup,
    Running,
}
