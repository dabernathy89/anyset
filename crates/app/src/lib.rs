#![forbid(unsafe_code)]

mod app;
mod view;

pub use app::{State, start};

rune::android_main!(app::start);
