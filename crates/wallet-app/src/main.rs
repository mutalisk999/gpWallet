//! GPWallet desktop application (GPUI).

mod app;
#[cfg(test)]
mod format_tests;
mod theme;
mod views;
mod widgets;

fn main() {
    app::run();
}
