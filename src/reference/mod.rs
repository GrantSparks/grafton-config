//! `${key.path}` references from one value to another.

mod resolve;
mod template;

pub use resolve::resolve;
pub use template::{InvalidReference, Template};
