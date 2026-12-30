//! A persistent scene book is inert. Only an explicit take resolves the current
//! capture selection for a recording. Window handles never reach the book.
mod assets;
mod book;
mod effects;
mod paint;
pub use effects::{Effects, Mask};
pub(crate) use paint::compile as compile_shader;
mod runtime;
mod transition;
pub(crate) use runtime::Player;
pub use transition::{Kind as Switch, Transition};
mod store;
pub use book::*;
pub use store::Store;
#[cfg(test)]
mod tests;
