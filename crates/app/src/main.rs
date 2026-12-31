#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod runtime;
use eframe::egui;
use vt_core::{shared::{Shared, SharedRef}, store::Store};

fn main() -> eframe::Result {
    let store = Store::open();
    // Two copies would fight over the controller and add a second virtual pad.
    let _ = std::fs::create_dir_all(&store.dir);
    let lock = std::fs::File::create(store.dir.join("vt-link.lock"));
    if matches!(lock.as_ref().map(|f| f.try_lock()), Ok(Err(std::fs::TryLockError::WouldBlock))) {
        eprintln!("vt-link: already running");
        return if std::env::args().any(|a| a == "--headless") { std::process::exit(1) } else { already_running() };
    }
    let settings = store.load_settings();
    let (profiles, problems) = store.load_all();
    for p in &problems { eprintln!("vt-link: {p}"); }
    let mut s = Shared { calibration: settings.calibration.clone(), ..Default::default() };
    if let Some(p) = profiles.iter().find(|p| p.name == settings.active_profile).or(profiles.first()) { s.profile = p.clone(); }
    let shared = SharedRef::new(s.into());
    let rt = runtime::Runtime::start(shared.clone());
    let quit = rt.quit_hook();
    if let Err(e) = ctrlc::set_handler(move || { quit(); std::process::exit(0); }) { eprintln!("vt-link: no signal handler: {e}"); }
    // Windows release builds have no console, so nothing could stop a headless copy.
    if !cfg!(windows) && std::env::args().any(|a| a == "--headless") {
        shared.lock().unwrap().armed = true;
        println!("vt-link: running headless, Ctrl+C to stop");
        loop { std::thread::park(); }
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("VT-LINK").with_app_id("vt-link").with_icon(vt_gui::icon())
            .with_inner_size([1360.0, 860.0]).with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    let r = eframe::run_native("vt-link", opts, Box::new(move |cc| Ok(Box::new(vt_gui::VtApp::new(cc, shared, store)))));
    drop(rt);
    r
}

fn already_running() -> eframe::Result {
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title("VT-LINK").with_inner_size([420.0, 90.0]).with_resizable(false), ..Default::default() };
    eframe::run_ui_native("vt-link", opts, |ui, _| {
        ui.centered_and_justified(|ui| ui.heading("VT-LINK is already running."));
    })
}
