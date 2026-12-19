//! GPWallet desktop application (GPUI).

// Release builds use the Windows GUI subsystem so launching the executable does
// not open a console window. Debug builds keep the console for development logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(test)]
mod format_tests;
mod theme;
mod views;
mod widgets;

fn main() {
    app::run();
}
