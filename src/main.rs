#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // no console in release

fn main() -> windows::core::Result<()> {
    explorer_panels::run()
}
