#![forbid(unsafe_code)]

mod app;
mod assets;
mod custom_workouts;
mod seed;
mod theme;
mod ui;
pub mod units;
mod view;

pub use app::{State, start};

rune::android_main!(app::start);

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_start() {
    app::start();
}
