#![forbid(unsafe_code)]

mod app;
mod view;

pub(crate) use app::State;

fn main() {
    app::start();
}
