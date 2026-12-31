//! VT-LINK cockpit GUI. Talks to the rest only through SharedRef and Store.
mod app;
mod art;
mod calibration;
mod cockpit;
mod edit;
mod editor;
mod picker;
mod profiles;
mod theme;
mod widgets;

pub use app::{Page, VtApp};

/// The app icon, for the window and anything else that wants it.
pub fn icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icon.png")).expect("bundled icon is a valid PNG")
}
