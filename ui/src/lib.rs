#![forbid(unsafe_code)]

//! Screens drawn in software, the same on a computer.

pub mod bmp;
pub mod canvas;
pub mod edit;
#[cfg(test)]
mod every_date;
pub mod fade;
pub mod font;
pub mod lang;
pub mod model;
pub mod pace;
pub mod palette;
pub mod picture;
pub mod qr;
pub mod screens;
pub mod slide;
pub mod text;

pub use canvas::Canvas;
pub use lang::{Label, Language, Locale, Marks};
