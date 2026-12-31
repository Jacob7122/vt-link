//! Renders the app off-screen to PNGs, without a window:
//! `cargo run -p vt-gui --example shots -- <out dir> [name filter]`
use eframe::egui::{Vec2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::{sync::Arc, time::Duration};
use vt_core::{engine::Engine, model::*, shared::*, store::Store};
use vt_gui::{Page, VtApp};

fn input() -> InputState {
    let cal = Calibration::default();
    let mut s = InputState { gear: 3, tuner: 6, axes: [0.42, -0.35, -0.55, 0.3, -0.5, 0.0, 0.35, 0.8], ..Default::default() };
    for (i, c) in cal.axes.iter().enumerate() {
        let v = s.axes[i];
        s.raw[i] = c.center + (v * if v >= 0.0 { c.max - c.center } else { c.center - c.min } as f32) as i32;
    }
    for b in [Button::RightJoyFire, Button::RightJoyMainWeapon, Button::MagazineChange, Button::F2, Button::Comm3, Button::ToggleFilter, Button::ToggleFuel, Button::Washing] { s.set(b, true); }
    s
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().expect("output folder"));
    let only = args.next().unwrap_or_default();
    std::fs::create_dir_all(&out).unwrap();
    for (tag, size) in [("1360x860", vec2(1360.0, 860.0)), ("1100x700", vec2(1100.0, 700.0))] {
        for name in ["main", "button", "axis", "track", "picker", "profiles", "calibration", "lamps", "warn", "fault", "boot"] {
            if name.contains(&only) { shot(&out.join(format!("{name}-{tag}.png")), name, size); }
        }
    }
}

fn shot(path: &std::path::Path, name: &str, size: Vec2) {
    let dir = std::env::temp_dir().join(format!("vt-shots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let input = input();
    let want = if ["track", "main", "warn"].contains(&name) { "Armored" } else { "F" };
    let all = Store::builtins();
    let profile = all.iter().find(|p| p.name.contains(want)).unwrap_or(&all[0]).clone();
    let mut e = Engine::new();
    e.tick(&InputState { gear: 3, tuner: 6, ..Default::default() }, &profile, Duration::from_millis(4));
    let mut frame = Default::default();
    for _ in 0..3 { frame = e.tick(&input, &profile, Duration::from_millis(4)); }
    let mut s = Shared { link: LinkStatus::Online, input, frame, profile, armed: name == "main", ..Default::default() };
    if name == "fault" {
        s.link = LinkStatus::NoAccess("Linux does not let your user open the controller yet. Install packaging/linux/70-vt-link.rules to /etc/udev/rules.d, then unplug the controller and plug it back in.".into());
        s.sink_error = Some("cannot open /dev/uinput: Permission denied. Load the uinput module and install the udev rule.".into());
    }
    let shared: SharedRef = Arc::new(s.into());
    let store = Store::at(dir.clone());
    let mut h: Harness<VtApp> = Harness::builder().with_size(size).with_step_dt(1.0 / 60.0).wgpu().build_eframe(|cc| {
        let mut app = VtApp::new(cc, shared, store);
        match name { "boot" => {}, "profiles" => app.goto(Page::Profiles), "calibration" => app.goto(Page::Calibration), "lamps" => app.goto(Page::Lamps), _ => app.goto(Page::Cockpit) }
        app
    });
    h.run_steps(if name == "boot" { 64 } else { 30 });
    let click = |h: &mut Harness<VtApp>, l: &str| { h.get_all_by_label(l).next().unwrap_or_else(|| panic!("{l}")).click(); h.run_steps(30); };
    match name {
        "button" => click(&mut h, "Main Weapon"),
        "axis" => click(&mut h, "Right Pedal"),
        "warn" => { click(&mut h, "Aim X"); click(&mut h, "Position"); }
        "track" => click(&mut h, "Aim X"),
        "picker" => { click(&mut h, "Chaff"); click(&mut h, "+ Add binding"); click(&mut h, "Keyboard"); }
        "calibration" => { click(&mut h, "Start capture"); }
        _ => {}
    }
    h.remove_cursor();
    h.run_steps(20);
    h.render().expect("render").save(path).unwrap();
    println!("{}", path.display());
    let _ = std::fs::remove_dir_all(&dir);
}
