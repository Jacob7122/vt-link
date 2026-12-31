//! Drives the real app through its accessibility tree, without a window or a GPU.
use eframe::egui::{self, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::{path::PathBuf, sync::Arc};
use vt_core::{model::*, profile::*, shared::*, store::Store};
use vt_gui::{Page, VtApp};

struct Rig { h: Harness<'static, VtApp>, shared: SharedRef, dir: PathBuf }
impl Rig {
    fn new(tag: &str, page: Page) -> Self {
        let dir = std::env::temp_dir().join(format!("vt-gui-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self::at(dir, page)
    }
    fn at(dir: PathBuf, page: Page) -> Self {
        let blank = Store::builtins().into_iter().find(|p| p.name == "Blank").unwrap();
        let shared: SharedRef = Arc::new(Shared { link: LinkStatus::Online, profile: blank, ..Default::default() }.into());
        let (s, store) = (shared.clone(), Store::at(dir.clone()));
        let h = Harness::builder().with_size(vec2(1360.0, 860.0)).build_eframe(|cc| { let mut a = VtApp::new(cc, s, store); a.goto(page); a });
        let mut r = Self { h, shared, dir };
        r.h.run_steps(5);
        r
    }
    fn click(&mut self, label: &str) {
        self.h.get_all_by_label(label).next().unwrap_or_else(|| panic!("no \"{label}\"")).click();
        self.h.run_steps(20);
    }
    fn profile(&self) -> Profile { self.shared.lock().unwrap().profile.clone() }
    fn says(&self, part: &str) -> bool { self.h.query_all_by_label_contains(part).next().is_some() }
}
impl Drop for Rig { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); let _ = std::fs::remove_file(&self.dir); } }

#[test]
fn arming_takes_the_guard_first_and_disarming_one_click() {
    let mut r = Rig::new("arm", Page::Cockpit);
    r.click("Lift guard");
    assert!(!r.shared.lock().unwrap().armed);
    r.click("Arm");
    assert!(r.shared.lock().unwrap().armed);
    r.click("Disarm");
    assert!(!r.shared.lock().unwrap().armed);
    // A guard left open closes by itself.
    r.click("Lift guard");
    r.h.run_steps(300);
    assert!(r.h.query_by_label("Lift guard").is_some());
}

#[test]
fn simulator_disarms_drives_shared_and_clears() {
    let mut r = Rig::new("sim", Page::Cockpit);
    r.shared.lock().unwrap().armed = true;
    r.click("SIMULATOR");
    { let s = r.shared.lock().unwrap(); assert!(s.sim.is_some() && !s.armed); }
    r.click("Fuel Flow Rate");
    r.click("Gear 4");
    let sim = r.shared.lock().unwrap().sim.clone().unwrap();
    assert!(sim.pressed(Button::ToggleFuel) && sim.gear == 4);
    // The aiming stick stays where it is dropped; pedals spring back.
    let at = r.h.get_by_label("Aiming Stick").rect().center();
    r.h.drag_at(at); r.h.run_steps(2);
    r.h.hover_at(at + vec2(40.0, 0.0)); r.h.run_steps(3);
    r.h.drop_at(at + vec2(40.0, 0.0)); r.h.run_steps(10);
    let x = r.shared.lock().unwrap().sim.clone().unwrap().axis(Axis::AimX);
    assert!(x > 0.3, "{x}");
    let ped = r.h.get_all_by_label("Right Pedal").next().unwrap().rect().center();
    r.h.drag_at(ped); r.h.run_steps(3);
    assert!(r.shared.lock().unwrap().sim.clone().unwrap().axis(Axis::PedalRight) > 0.3);
    r.h.drop_at(ped); r.h.run_steps(3);
    assert_eq!(r.shared.lock().unwrap().sim.clone().unwrap().axis(Axis::PedalRight), 0.0);
    r.click("SIMULATOR");
    assert!(r.shared.lock().unwrap().sim.is_none());
}

#[test]
fn mapping_a_key_forks_the_preset_saves_and_reverts() {
    let mut r = Rig::new("map", Page::Cockpit);
    r.click("Chaff");
    r.click("+ Add binding");
    r.click("Press a key to map it");
    r.h.key_press(egui::Key::V);
    r.h.run_steps(10);
    let p = r.profile();
    assert_eq!((p.name.as_str(), p.builtin), ("Blank CUSTOM", false));
    assert_eq!(p.bindings, vec![Binding { source: Source::Button(Button::Chaff), target: Target::Key(Key::V), mode: Mode::Hold }]);
    r.click("Save");
    let store = Store::at(r.dir.clone());
    assert!(store.load_all().0.iter().any(|q| q.name == p.name && q.bindings == p.bindings));
    assert_eq!(store.load_settings().active_profile, "Blank CUSTOM");
    r.click("Remove binding");
    assert!(r.profile().bindings.is_empty());
    r.click("Revert");
    assert_eq!(r.profile().bindings, p.bindings);
}

#[test]
fn aim_to_mouse_turns_track_on_and_says_so() {
    let mut r = Rig::new("track", Page::Cockpit);
    r.click("Aim X");
    r.click("+ Analog");
    r.click("Mouse Move X");
    assert_eq!(r.profile().tuning[Axis::AimX.index()].style, AxisStyle::Track { edge: 0.85 });
    assert!(r.says("set to Track"));
    r.click("Position");
    assert_eq!(r.profile().tuning[Axis::AimX.index()].style, AxisStyle::Position);
    assert!(r.says("WARNING"));
}

#[test]
fn listening_selects_the_control_that_moved() {
    let mut r = Rig::new("listen", Page::Cockpit);
    r.click("Press a control to select it");
    r.shared.lock().unwrap().input.axes[Axis::PedalMiddle.index()] = 0.9;
    r.h.run_steps(3);
    assert!(r.h.query_by_label("+ Digital zone").is_some());
}

#[test]
fn store_errors_are_shown() {
    // A file where the folder should be makes every write fail.
    let dir = std::env::temp_dir().join(format!("vt-gui-{}-blocked", std::process::id()));
    std::fs::write(&dir, "x").unwrap();
    let mut r = Rig::at(dir, Page::Profiles);
    let shown = |r: &Rig| r.h.query_all_by_label("Dismiss").count();
    let before = shown(&r);
    r.click("+ New");
    assert_eq!(shown(&r), before + 1);
    // Errors wait for the pilot.
    r.h.run_steps(400);
    assert_eq!(shown(&r), before + 1);
    r.click("Dismiss");
    assert_eq!(shown(&r), before);
}

#[test]
fn profiles_duplicate_activate_rename_delete() {
    let mut r = Rig::new("prof", Page::Profiles);
    r.click("Duplicate");
    r.click("Activate");
    assert_eq!(r.profile().name, "Blank COPY");
    r.click("Rename");
    r.h.event(egui::Event::Text(" 7".into()));
    r.h.run_steps(5);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(10);
    let name = r.profile().name;
    assert!(name.contains('7') && Store::at(r.dir.clone()).load_all().0.iter().any(|p| p.name == name), "{name}");
    r.click("Delete");
    r.h.get_all_by_label("Delete").last().unwrap().click();
    r.h.run_steps(20);
    assert!(r.profile().builtin);
    assert!(!Store::at(r.dir.clone()).load_all().0.iter().any(|p| !p.builtin));
}
