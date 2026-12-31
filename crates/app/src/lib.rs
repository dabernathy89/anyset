#![forbid(unsafe_code)]

mod app;
mod assets;
mod seed;
mod theme;
mod ui;
mod view;

pub use app::{State, start};

rune::android_main!(app::start);
