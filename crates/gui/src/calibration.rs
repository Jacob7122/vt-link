//! Calibration: live raw values and the guided capture.
use crate::{app::VtApp, art, edit::*, theme::*, widgets::*};
use eframe::egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::time::{Duration, Instant};
use vt_core::{model::*, shared::LinkStatus};

#[derive(Default)]
enum Step { #[default] Idle, Rest(Capture, Option<Instant>), Sweep(Capture), Done(Vec<Axis>) }
#[derive(Default)]
pub(crate) struct CalView { step: Step }
impl CalView {
    pub fn running(&self) -> bool { matches!(self.step, Step::Rest(..) | Step::Sweep(_)) }
    pub fn abort(&mut self) { self.step = Step::Idle; }
}
const REST: Duration = Duration::from_millis(700);

impl VtApp {
    pub(crate) fn calibration(&mut self, ui: &mut Ui, r: Rect) {
        let gw = (r.width() * 0.30).clamp(330.0, 420.0);
        let raw = self.snap.input.raw;
        // Values from a missing controller are zeros and must not be learnt.
        if self.calv.running() && !self.cal_ready() { self.calv.abort(); self.error("Calibration stopped: the controller went away. Nothing was changed."); }
        match &mut self.calv.step {
            Step::Rest(c, Some(since)) => { c.feed(&raw); if since.elapsed() >= REST { c.set_center(); let c = c.clone(); self.calv.step = Step::Sweep(c); } }
            Step::Sweep(c) => c.feed(&raw),
            _ => {}
        }
        self.axes(ui, r.with_max_x(r.right() - gw - 13.0));
        panel(ui, r.with_min_x(r.right() - gw), "Guided capture", |ui| self.guide(ui));
    }
    fn cal_ready(&self) -> bool { self.snap.link == LinkStatus::Online && self.sim.is_none() }

    fn guide(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        // Three step markers
        let now = match &self.calv.step { Step::Idle => 0, Step::Rest(..) => 1, Step::Sweep(_) => 2, Step::Done(_) => 3 };
        let (r, _) = ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
        for (i, n) in ["CENTRE", "SWEEP", "DONE"].iter().enumerate() {
            let c = pos2(r.left() + w * (i as f32 + 0.5) / 3.0, r.top() + 14.0);
            let p = ui.painter();
            if i > 0 { p.hline(c.x - w / 3.0 + 14.0..=c.x - 14.0, c.y, Stroke::new(2.0, if now > i { ACID } else { MOSS })); }
            art::lamp(p, c, 8.0, if now == i + 1 && now < 3 { AMBER } else { ACID }, if now > i { 1.0 } else { 0.0 });
            p.text(c + vec2(0.0, 25.0), Align2::CENTER_CENTER, *n, wide(10.0), if now > i { TEXT } else { DIM });
        }
        ui.add_space(6.0);
        let live = self.cal_ready();
        if !live {
            para(ui, if self.sim.is_some() { "The simulator is on. Switch it off to calibrate the real controller." } else { "No controller is connected. Plug it in to calibrate; the saved values stay in use until then." }, AMBER);
        }
        let mut next = None;
        let mut apply = false;
        match &self.calv.step {
            Step::Idle => {
                para(ui, "Teaches VT-LINK where the middle of each stick is and how far everything travels.", TEXT);
                ui.add_space(6.0);
                ui.add_enabled_ui(live, |ui| if btn_w(ui, "Start capture", Kind::Go, w).clicked() { next = Some(Step::Rest(Capture::new(), None)); });
            }
            Step::Rest(_, None) => {
                para(ui, "1. Put the right aiming stick in the middle by hand. It stays where you leave it, so it will not centre itself.", TEXT);
                para(ui, "2. Let go of everything and take your feet off the pedals.", TEXT);
                ui.add_space(6.0);
                if btn_w(ui, "Read the centre", Kind::Go, w).clicked() { next = Some(Step::Rest(Capture::new(), Some(Instant::now()))); }
                if btn_w(ui, "Cancel", Kind::Plain, w).clicked() { next = Some(Step::Idle); }
            }
            Step::Rest(_, Some(_)) => { para(ui, "Reading the centre. Do not touch anything.", AMBER); }
            Step::Sweep(c) => {
                para(ui, "Now move everything to its limits: both sticks in full circles, the lever left and right, each pedal to the floor.", TEXT);
                ui.add_space(4.0);
                for a in Axis::ALL {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 21.0), Sense::hover());
                    let k = c.swept(*a);
                    let p = ui.painter();
                    art::lamp(p, r.left_center() + vec2(8.0, 0.0), 4.5, ACID, if k >= 1.0 { 1.0 } else { 0.0 });
                    p.text(r.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, axis_name(*a), body(14.0), if k >= 1.0 { TEXT } else { DIM });
                    let b = Rect::from_min_max(pos2(r.left() + 130.0, r.center().y - 4.0), pos2(r.right(), r.center().y + 4.0));
                    art::well(p, b, 3.0);
                    p.rect_filled(b.shrink(2.0).with_max_x(b.left() + 2.0 + (b.width() - 4.0) * k), 0.0, if k >= 1.0 { ACID } else { AMBER });
                }
                ui.add_space(4.0);
                let n = Axis::ALL.iter().filter(|a| c.swept(**a) >= 1.0).count();
                ui.add_enabled_ui(n > 0, |ui| if btn_w(ui, &format!("Apply {n} of 8 axes"), Kind::Go, w).clicked() { apply = true; });
                if n < 8 { para(ui, "Axes that were not moved keep their old values.", DIM); }
                if btn_w(ui, "Cancel", Kind::Plain, w).clicked() { next = Some(Step::Idle); }
            }
            Step::Done(done) => {
                para(ui, &format!("Saved {} of 8 axes. The bars should now reach both ends, and rest at zero in the middle.", done.len()), TEXT);
                ui.add_space(6.0);
                if btn_w(ui, "Capture again", Kind::Plain, w).clicked() { next = Some(Step::Idle); }
            }
        }
        if apply && let Step::Sweep(c) = &self.calv.step {
            let (cal, done) = c.finish(&self.cal);
            self.set_calibration(cal);
            next = Some(Step::Done(done));
        }
        if let Some(s) = next { self.calv.step = s; }
        if !self.calv.running() {
            ui.add_space(10.0);
            caption(ui, "Factory values");
            if btn_w(ui, "Reset all axes", Kind::Danger, w).clicked() { self.set_calibration(Calibration::default()); self.info("All axes are back to factory values"); }
        }
    }

    fn axes(&mut self, ui: &mut Ui, r: Rect) {
        let mut reset = None;
        panel(ui, r, "Axis board", |ui| {
            let a = ui.available_rect_before_wrap();
            let h = (a.height() / 8.0).min(78.0);
            for (i, x) in Axis::ALL.iter().enumerate() {
                let c = Rect::from_min_size(a.min + vec2(0.0, i as f32 * h), vec2(a.width(), h - 6.0));
                let cal = self.cal.axes[i];
                let raw = self.snap.input.raw[i];
                let v = self.snap.input.axes[i];
                let p = ui.painter();
                art::glass(p, c, [8.0, 0.0, 8.0, 0.0], 0.08);
                p.text(pos2(c.left() + 14.0, c.center().y - 9.0), Align2::LEFT_CENTER, axis_name(*x).to_uppercase(), wide(11.0), TEXT);
                p.text(pos2(c.left() + 14.0, c.center().y + 10.0), Align2::LEFT_CENTER, format!("RAW {raw}"), body(14.0), AMBER);
                // Full wire range with the calibrated window inside it
                let b = Rect::from_min_max(pos2(c.left() + 178.0, c.center().y - 13.0), pos2(c.right() - 150.0, c.center().y - 1.0));
                let (lo, hi) = if x.is_signed() { (-32768.0, 32767.0) } else { (0.0, 65535.0) };
                let at = |v: i32| b.left() + 2.0 + (v as f32 - lo) / (hi - lo) * (b.width() - 4.0);
                art::well(p, b, 4.0);
                p.rect_filled(Rect::from_x_y_ranges(at(cal.min)..=at(cal.max), b.shrink(4.0).y_range()), 0.0, Color32::from_rgb(48, 80, 16));
                p.rect_filled(Rect::from_x_y_ranges(at(raw.min(cal.center))..=at(raw.max(cal.center)), b.shrink(3.0).y_range()), 0.0, ACID);
                for (m, n, al) in [(cal.min, "MIN", Align2::LEFT_TOP), (cal.center, "CENTRE", Align2::CENTER_TOP), (cal.max, "MAX", Align2::RIGHT_TOP)] {
                    if x.is_pedal() && n == "CENTRE" { continue; }
                    p.vline(at(m), b.y_range().expand(2.0), Stroke::new(1.5, STENCIL));
                    p.text(pos2(at(m), b.bottom() + 3.0), al, format!("{n} {m}"), body(12.0), DIM);
                }
                p.vline(at(raw), b.y_range().expand(5.0), Stroke::new(2.5, AMBER));
                p.text(pos2(c.right() - 82.0, c.center().y), Align2::RIGHT_CENTER, format!("{:+.0}%", v * 100.0), body(19.0), if v.abs() > 0.01 { ACID_HOT } else { DIM });
                let q = Rect::from_center_size(pos2(c.right() - 40.0, c.center().y), vec2(64.0, 28.0));
                if ui.push_id(i, |ui| reset_btn(ui, q)).inner { reset = Some(i); }
            }
        });
        if let Some(i) = reset {
            let mut cal = self.cal.clone();
            cal.axes[i] = Calibration::default().axes[i];
            self.set_calibration(cal);
        }
    }
}
fn reset_btn(ui: &mut Ui, r: Rect) -> bool { at(ui, r, |ui| btn_w(ui, "Reset", Kind::Plain, r.width()).clicked()) }
