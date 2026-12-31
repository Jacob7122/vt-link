//! The window: header, navigation, status bulletins, page switching and the
//! hand-off to the I/O thread.
use crate::{art::{self, Tex}, calibration::CalView, cockpit::{Cockpit, Sim}, edit::*, picker::Picker, profiles::ProfView, theme::*, widgets::*};
use eframe::egui::{self, Align, Align2, Color32, Context, CursorIcon, Layout, Rect, Role, Sense, Stroke, Ui, Vec2, ViewportCommand, WidgetInfo, pos2, vec2};
use std::time::{Duration, Instant};
use vt_core::{engine::Engine, model::*, profile::*, shared::*, store::{Settings, Store}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page { Cockpit, Profiles, Calibration, Lamps }

/// What one frame needs from the I/O thread, copied out under the lock.
#[derive(Clone, Default)]
pub(crate) struct Snap { pub link: LinkStatus, pub sink_error: Option<String>, pub input: InputState, pub frame: OutputFrame, pub armed: bool, pub lamp_test: bool }

pub(crate) struct Notice { pub error: bool, pub text: String, at: Instant }
/// What to do once unsaved changes are dealt with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Next { Activate(String), Close }
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask { Unsaved(Next), Delete(String) }

const BOOT: f32 = 1.9;
const GUARD: f32 = 4.0;

pub struct VtApp {
    shared: SharedRef,
    pub(crate) store: Store,
    pub(crate) deck: Deck,
    pushed: Profile,
    pub(crate) cal: Calibration,
    pub(crate) snap: Snap,
    pub(crate) tex: Tex,
    pub(crate) t: f32,
    page: Page,
    pub(crate) sel: Option<Sel>,
    pub(crate) sim: Option<Sim>,
    /// Input snapshot that "press a control" compares against.
    pub(crate) listen: Option<InputState>,
    pub(crate) picker: Option<Picker>,
    pub(crate) ask: Option<Ask>,
    pub(crate) notices: Vec<Notice>,
    pub(crate) prof: ProfView,
    pub(crate) calv: CalView,
    pub(crate) lamps: Lamps,
    engine: Engine,
    last_frame: Instant,
    last_active: Instant,
    guard_until: f32,
    boot: f32,
    closing: bool,
    mouse: Vec2,
    /// Recent aim positions for the header scope.
    trace: std::collections::VecDeque<[f32; 2]>,
}

impl VtApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: SharedRef, store: Store) -> Self {
        install(&cc.egui_ctx);
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Icon(Some(crate::icon().into())));
        let (library, problems) = store.load_all();
        let (active, cal) = { let s = shared.lock().unwrap(); (s.profile.clone(), s.calibration.clone()) };
        let now = Instant::now();
        Self {
            tex: Tex::new(&cc.egui_ctx), prof: ProfView::new(&active.name), calv: CalView::default(),
            deck: Deck::new(library, &active), pushed: active, cal, shared, store,
            snap: Snap::default(), t: 0.0, page: Page::Cockpit, sel: None, sim: None, listen: None, picker: None, ask: None,
            notices: problems.into_iter().map(|p| Notice { error: true, text: format!("Skipped a broken profile: {p}"), at: now }).collect(),
            lamps: Lamps::default(), engine: Engine::new(), last_frame: now, last_active: now, guard_until: 0.0, boot: 0.0, closing: false, mouse: Vec2::ZERO, trace: Default::default(),
        }
    }
    /// Opens a page directly and skips the start-up sequence.
    pub fn goto(&mut self, page: Page) { self.page = page; self.boot = BOOT; }

    pub(crate) fn error(&mut self, text: impl Into<String>) { self.notices.push(Notice { error: true, text: text.into(), at: Instant::now() }); }
    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.notices.retain(|n| n.error);
        self.notices.push(Notice { error: false, text: text.into(), at: Instant::now() });
    }
    pub(crate) fn report<T>(&mut self, r: Result<T, String>) -> Option<T> { r.map_err(|e| self.error(e)).ok() }

    pub(crate) fn persist(&mut self) {
        let s = Settings { active_profile: self.deck.base().into(), calibration: self.cal.clone() };
        if let Err(e) = self.store.save_settings(&s) { self.error(format!("Settings were not saved. {e}")); }
    }
    pub(crate) fn save(&mut self) -> bool {
        if self.report(self.store.save(&self.deck.work)).is_none() { return false; }
        self.deck.saved();
        self.prof.cursor = self.deck.work.name.clone();
        self.persist();
        self.info(format!("Saved {}", self.deck.work.name));
        true
    }
    /// Switches profile, asking first when there are unsaved changes.
    pub(crate) fn activate(&mut self, name: &str) {
        if self.deck.dirty() { self.ask = Some(Ask::Unsaved(Next::Activate(name.into()))); return; }
        if self.deck.activate(name) { self.prof.cursor = name.into(); self.persist(); }
    }
    pub(crate) fn set_calibration(&mut self, cal: Calibration) {
        self.shared.lock().unwrap().calibration = cal.clone();
        self.cal = cal;
        self.persist();
    }
    fn set_sim(&mut self, on: bool) {
        self.sim = on.then(Sim::new);
        let mut s = self.shared.lock().unwrap();
        s.sim = self.sim.as_ref().map(|s| s.state.clone());
        // Mouse clicks must not start driving the desktop unannounced.
        let disarmed = on && std::mem::take(&mut s.armed);
        drop(s);
        if disarmed { self.info("Simulator on. Output went back to safe; arm again to send it."); }
    }

    fn sync_in(&mut self) {
        let s = self.shared.lock().unwrap();
        let mut snap = Snap { link: s.link.clone(), sink_error: s.sink_error.clone(), input: s.input.clone(), frame: s.frame.clone(), armed: s.armed, lamp_test: s.lamp_test };
        drop(s);
        if let Some(sim) = &self.sim { snap.input = sim.state.clone(); }
        if snap.input != self.snap.input || snap.frame != self.snap.frame { self.last_active = Instant::now(); }
        self.trace.push_back([snap.input.axis(Axis::AimX), snap.input.axis(Axis::AimY)]);
        if self.trace.len() > 160 { self.trace.pop_front(); }
        self.snap = snap;
        let dt = self.last_frame.elapsed();
        self.last_frame = Instant::now();
        self.lamps = if self.snap.lamp_test { Lamps([15; 38]) } else { self.engine.lamps(&self.snap.input, &self.deck.work, dt) };
        // Deltas are per tick, so smooth them into something the eye can follow.
        let f = &self.snap.frame;
        self.mouse = self.mouse * 0.8 + vec2(f.mouse_dx as f32, f.mouse_dy as f32) * 0.2;
    }
    fn sync_out(&mut self) {
        let changed = self.deck.work != self.pushed;
        if !changed && self.sim.is_none() { return; }
        if changed { self.pushed = self.deck.work.clone(); }
        let (p, sim) = (changed.then(|| self.pushed.clone()), self.sim.as_ref().map(|s| s.state.clone()));
        let mut s = self.shared.lock().unwrap();
        if let Some(p) = p { s.profile = p; }
        if sim.is_some() { s.sim = sim; }
    }

    fn header(&mut self, ui: &mut Ui, r: Rect) {
        let armed = self.snap.armed;
        let online = self.snap.link == LinkStatus::Online || self.sim.is_some();
        let p = ui.painter();
        art::plate(p, &self.tex, r, [0.0; 4], Color32::from_rgb(44, 51, 42), Color32::from_rgb(17, 21, 16));
        p.hline(r.x_range(), r.bottom(), Stroke::new(2.0, if armed { RED } else { fade(ACID, 0.7) }));
        art::halo(p, Rect::from_min_max(pos2(r.left(), r.bottom() - 1.0), r.right_bottom()), 16.0, if armed { RED } else { ACID }, 0.35);
        let c = pos2(r.left() + 42.0, r.center().y);
        p.circle_filled(c, 31.0, Color32::from_rgb(5, 9, 4));
        p.circle_stroke(c, 31.0, Stroke::new(1.5, Color32::from_rgb(92, 102, 84)));
        art::core(p, c, 23.0, self.t, if online { 1.0 } else { 0.35 + 0.2 * (self.t * 2.0).sin() }, if armed { Color32::from_rgb(255, 120, 20) } else { ACID });
        let t = art::lit_text(p, pos2(r.left() + 86.0, r.center().y - 8.0), Align2::LEFT_CENTER, "VT-LINK", wide(25.0), ACID_HOT);
        p.text(pos2(t.left() + 1.0, r.center().y + 18.0), Align2::LEFT_CENTER, "VERTICAL TANK CONTROL INTERFACE", body(13.0), DIM);

        // Status board
        let arm = Rect::from_min_size(pos2(r.right() - 288.0, r.top() + 8.0), vec2(276.0, r.height() - 17.0));
        let board = Rect::from_min_max(pos2(t.left() + 224.0, r.top() + 10.0), pos2(arm.left() - 14.0, r.bottom() - 11.0));
        art::well(p, board, 8.0);
        let blink = 0.5 + 0.5 * (self.t * 5.0).sin();
        let link = match &self.snap.link {
            _ if self.sim.is_some() => (AMBER, 1.0, "SIMULATOR DRIVING THE CONTROLS".to_string()),
            LinkStatus::Searching => (AMBER, blink, "SEARCHING, PLUG IT IN".into()),
            LinkStatus::NoAccess(_) => (RED, 1.0, "FOUND, BUT ACCESS IS DENIED".into()),
            LinkStatus::Online => (ACID, 1.0, "ONLINE".into()),
            LinkStatus::Error(_) => (RED, blink, "LINK ERROR".into()),
        };
        let out = if self.snap.sink_error.is_some() { (RED, 1.0, "UNAVAILABLE".to_string()) } else { (ACID, 1.0, "READY".into()) };
        for (i, (name, (col, on, s))) in [("CONTROLLER", link), ("OUTPUT", out)].into_iter().enumerate() {
            let y = board.top() + board.height() * (0.28 + 0.44 * i as f32);
            art::lamp(p, pos2(board.left() + 17.0, y), 5.0, col, on);
            p.text(pos2(board.left() + 32.0, y), Align2::LEFT_CENTER, name, body(13.0), DIM);
            art::fit_text(p, pos2(board.left() + 110.0, y), Align2::LEFT_CENTER, &s, body(15.0), mix(col, Color32::WHITE, 0.35), board.width() - 116.0);
        }
        // Scope on the free end of the board
        let sc = Rect::from_min_max(pos2(board.right() - (board.width() - 330.0).min(300.0), board.top() + 4.0), board.max - vec2(8.0, 4.0));
        if sc.width() > 110.0 {
            for i in 0..=8 { p.vline(sc.left() + sc.width() * i as f32 / 8.0, sc.y_range(), Stroke::new(1.0, fade(MOSS, 0.4))); }
            p.hline(sc.x_range(), sc.center().y, Stroke::new(1.0, fade(MOSS, 0.8)));
            for (k, c) in [(1, fade(AMBER, 0.8)), (0, ACID)] {
                let pts: Vec<_> = self.trace.iter().rev().enumerate().map(|(i, v)| pos2(sc.right() - i as f32 * sc.width() / 159.0, sc.center().y + v[k] * sc.height() * 0.42)).collect();
                if pts.len() > 1 { p.line(pts, Stroke::new(1.5, c)); }
            }
            for (i, (s, c)) in [("AIM X", ACID), ("AIM Y", AMBER)].into_iter().enumerate() { p.text(pos2(sc.left() + 4.0, sc.top() + 8.0 + i as f32 * 14.0), Align2::LEFT_CENTER, s, body(12.0), c); }
        }
        self.arm(ui, arm);
    }

    /// Lift the guard, then arm. Disarming takes one click.
    fn arm(&mut self, ui: &mut Ui, r: Rect) {
        let armed = self.snap.armed;
        let open = armed || self.t < self.guard_until;
        let resp = ui.interact(r, egui::Id::unique("arm"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let label = if armed { "Disarm" } else if open { "Arm" } else { "Lift guard" };
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        if resp.clicked() {
            if open {
                self.shared.lock().unwrap().armed = !armed;
                self.snap.armed = !armed;
                self.guard_until = 0.0;
            } else { self.guard_until = self.t + GUARD; }
        }
        let k = ui.ctx().animate_bool_with_time(resp.id, open, 0.18);
        let hv = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
        let p = ui.painter();
        let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();
        if armed { art::halo(p, r, 26.0, RED, 0.35 + 0.25 * pulse); }
        art::hazard(p, r, 11.0, if armed { mix(Color32::from_rgb(200, 40, 20), RED, pulse) } else { Color32::from_rgb(216, 164, 20) });
        art::rect_line(p, r, 1.0, VOID);
        let q = r.shrink(6.0);
        art::plate(p, &self.tex, q, [0.0; 4], if armed { Color32::from_rgb(110, 26, 14) } else { Color32::from_rgb(48, 54, 45) }, if armed { Color32::from_rgb(44, 8, 4) } else { Color32::from_rgb(20, 24, 19) });
        // The switch on the right
        let sw = Rect::from_min_max(pos2(q.right() - 88.0, q.top() + 4.0), q.max - vec2(5.0, 4.0));
        art::well(p, sw, 5.0);
        let b = sw.shrink(4.0);
        let (txt, col) = if armed { ("DISARM", RED) } else { ("ARM", RED) };
        let lit = if armed { 0.75 + 0.25 * pulse } else { 0.28 + 0.4 * hv };
        art::grad(p, &art::cut(b, 4.0), mix(Color32::from_rgb(60, 16, 10), col, lit), mix(Color32::from_rgb(22, 6, 4), col, lit * 0.45));
        art::halo(p, b, 14.0, RED, 0.35 * lit * k);
        p.text(b.center(), Align2::CENTER_CENTER, txt, wide(12.0), Color32::from_rgb(255, 236, 226));
        if k < 1.0 {
            // Guard cover, sliding up as it opens
            let g = sw.with_max_y(sw.bottom() - (sw.height() - 5.0) * k);
            art::hazard(p, g, 9.0, Color32::from_rgb(216, 164, 20));
            art::rect_line(p, g, 2.0, Color32::from_rgb(60, 48, 10));
            if k < 0.05 {
                let m = Rect::from_center_size(g.center(), vec2(58.0, 18.0));
                p.rect_filled(m, 0.0, Color32::from_rgb(20, 18, 8));
                p.text(m.center(), Align2::CENTER_CENTER, "GUARD", body(13.0), mix(AMBER, Color32::WHITE, 0.3 + 0.5 * hv));
            }
        }
        let x = q.left() + 12.0;
        let (a, sub, c) = if armed { ("OUTPUT LIVE", "Your PC receives every input", Color32::from_rgb(255, 214, 196)) }
            else if open { ("GUARD OPEN", "Click ARM to go live", AMBER) } else { ("OUTPUT SAFE", "Click to lift the guard", STENCIL) };
        p.text(pos2(x, q.center().y - 8.0), Align2::LEFT_CENTER, a, wide(13.5), c);
        p.text(pos2(x, q.center().y + 11.0), Align2::LEFT_CENTER, sub, body(13.0), if armed { Color32::from_rgb(255, 190, 170) } else { mix(STENCIL, DIM, 0.4) });
    }

    fn nav(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter();
        art::grad(p, &art::cut(r, 0.0), fade(Color32::from_rgb(26, 48, 12), 0.75), fade(VOID, 0.7));
        art::ribs(p, r, 4.0, 0.05);
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, fade(ACID, 0.4)));
        let mut x = r.left() + 12.0;
        for (page, name) in [(Page::Cockpit, "COCKPIT"), (Page::Profiles, "PROFILES"), (Page::Calibration, "CALIBRATION"), (Page::Lamps, "LAMPS")] {
            let g = ui.painter().layout_no_wrap(name.into(), wide(11.5), TEXT);
            let b = Rect::from_min_size(pos2(x, r.top() + 5.0), vec2(g.size().x + 30.0, r.height() - 5.0));
            let resp = ui.interact(b, egui::Id::unique(("nav", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = self.page == page;
            resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
            if resp.clicked() { self.page = page; self.calv.abort(); }
            let k = ui.ctx().animate_bool(resp.id, on).max(0.45 * ui.ctx().animate_bool(resp.id.with("h"), resp.hovered()));
            let p = ui.painter();
            art::halo(p, b, 16.0, ACID, 0.28 * k);
            let pts = art::chamfer(b, [10.0, 0.0, 0.0, 0.0]);
            art::grad(p, &pts, mix(Color32::from_rgb(30, 52, 15), ACID, k * 0.9), mix(Color32::from_rgb(12, 22, 7), Color32::from_rgb(70, 118, 8), k));
            art::outline(p, pts, Stroke::new(1.0, mix(MOSS, ACID_HOT, k)));
            let at = Align2::CENTER_CENTER.anchor_size(b.center(), g.size()).min;
            p.galley_with_override_text_color(at, g, if k > 0.7 { VOID } else { TEXT });
            x = b.right() + 5.0;
        }
        let dirty = self.deck.dirty();
        let rest = Rect::from_min_max(pos2(x + 8.0, r.top() + 5.0), pos2(r.right() - 12.0, r.bottom()));
        let mut sim = self.sim.is_some();
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest).layout(Layout::right_to_left(Align::Center)), |ui| {
            if check(ui, "SIMULATOR", &mut sim) { self.set_sim(sim); }
            ui.add_space(8.0);
            ui.add_enabled_ui(dirty, |ui| {
                if btn(ui, "Revert", if dirty { Kind::Warn } else { Kind::Plain }).clicked() { self.deck.revert(); self.prof.cursor = self.deck.work.name.clone(); }
                if btn(ui, "Save", if dirty { Kind::Go } else { Kind::Plain }).clicked() { self.save(); }
            });
            let r = ui.available_rect_before_wrap();
            let p = ui.painter();
            let right = r.right() - 4.0;
            art::lamp(p, pos2(right - 5.0, r.center().y), 4.0, if dirty { AMBER } else { ACID }, 1.0);
            let w = r.width() - 24.0;
            art::fit_text(p, pos2(right - 18.0, r.center().y - 7.0), Align2::RIGHT_CENTER, &self.deck.work.name, body(15.0), ACID_HOT, w);
            art::fit_text(p, pos2(right - 18.0, r.center().y + 8.0), Align2::RIGHT_CENTER, if dirty { "UNSAVED CHANGES" } else { "ACTIVE PROFILE" }, body(12.0), if dirty { AMBER } else { DIM }, w);
        });
    }

    /// Full-width lines for anything that needs the user: link and output faults with their fix, store errors, confirmations.
    fn bulletins(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        self.notices.retain(|n| n.error || n.at.elapsed() < Duration::from_secs(4));
        let mut rows: Vec<(Option<usize>, Color32, String)> = vec![];
        if self.sim.is_none() { match &self.snap.link {
            LinkStatus::NoAccess(s) | LinkStatus::Error(s) => rows.push((None, RED, format!("Controller: {s}"))), _ => {}
        } }
        if let Some(e) = &self.snap.sink_error { rows.push((None, RED, format!("Output: {e}"))); }
        // The newest few; dismissing one brings up the next.
        for (i, n) in self.notices.iter().enumerate().rev().take(3) { rows.push((Some(i), if n.error { RED } else { ACID }, n.text.clone())); }
        let mut y = r.top();
        let mut gone = None;
        for (id, col, s) in rows {
            let g = ui.painter().layout(s, body(14.0), mix(col, Color32::WHITE, 0.72), r.width() - 80.0);
            let b = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), g.size().y + 10.0));
            let p = ui.painter();
            art::grad(p, &art::cut(b, 0.0), mix(VOID, col, 0.24), mix(VOID, col, 0.12));
            art::hazard(p, b.with_max_x(b.left() + 26.0), 6.0, col);
            p.hline(b.x_range(), b.bottom(), Stroke::new(1.0, fade(col, 0.8)));
            let said = g.text().to_string();
            p.galley(pos2(b.left() + 38.0, b.top() + 5.0), g, TEXT);
            ui.interact(b.with_max_x(b.right() - 40.0), egui::Id::unique(("bulletin", said.as_str())), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
            if let Some(i) = id && ui.put(Rect::from_center_size(pos2(b.right() - 20.0, b.center().y), Vec2::splat(24.0)), |ui: &mut Ui| cross(ui, "Dismiss")).clicked() { gone = Some(i); }
            y = b.bottom() + 1.0;
        }
        if let Some(i) = gone { self.notices.remove(i); }
        y - r.top()
    }

    fn monitor(&mut self, ui: &mut Ui, r: Rect) {
        let f = &self.snap.frame;
        let live = self.snap.armed;
        let p = ui.painter();
        art::glass(p, r, [14.0, 0.0, 14.0, 0.0], 0.15);
        let tab = Rect::from_min_size(r.min, vec2(26.0, r.height()));
        art::grad(p, &art::chamfer(tab, [14.0, 0.0, 0.0, 0.0]), fade(if live { RED } else { ACID }, 0.40), fade(if live { RED } else { ACID }, 0.12));
        let g = p.layout_no_wrap(if live { "LIVE" } else { "SAFE" }.into(), wide(10.0), TEXT);
        p.add(egui::epaint::TextShape { angle: -std::f32::consts::FRAC_PI_2, ..egui::epaint::TextShape::new(pos2(tab.center().x - g.size().y / 2.0, tab.center().y + g.size().x / 2.0), g, TEXT) });
        let cy = r.center().y;
        let mut x = tab.right() + 12.0;
        let on = |b: PadButton| f.pad.buttons >> b.index() & 1 == 1;
        let ax = |a: PadAxis| f.pad.axes[a.index()];
        let key = |c: egui::Pos2, s: Vec2, t: &str, on: bool, col: Color32| {
            let q = Rect::from_center_size(c, s);
            if on { art::halo(p, q, 12.0, col, 0.4); }
            art::grad(p, &art::cut(q, 4.0), if on { col } else { Color32::from_rgb(34, 46, 26) }, if on { mix(col, VOID, 0.4) } else { Color32::from_rgb(12, 18, 9) });
            art::outline(p, art::cut(q, 4.0), Stroke::new(1.0, if on { ACID_HOT } else { MOSS }));
            p.text(c, Align2::CENTER_CENTER, t, body(12.0), if on { VOID } else { DIM });
        };
        let stick = |c: egui::Pos2, v: Vec2, t: &str, on: bool| {
            let rad = 25.0;
            p.circle_filled(c, rad, Color32::from_rgb(4, 8, 3));
            p.circle_stroke(c, rad, Stroke::new(1.0, if on { ACID_HOT } else { MOSS }));
            p.line_segment([c - vec2(rad, 0.0), c + vec2(rad, 0.0)], Stroke::new(1.0, fade(MOSS, 0.5)));
            p.line_segment([c - vec2(0.0, rad), c + vec2(0.0, rad)], Stroke::new(1.0, fade(MOSS, 0.5)));
            let v = if v.length() > 1.0 { v.normalized() } else { v };
            let d = c + v * (rad - 5.0);
            p.line_segment([c, d], Stroke::new(2.0, fade(ACID, 0.6)));
            art::glow(p, d, Vec2::splat(12.0), ACID, 0.5);
            p.circle_filled(d, 5.0, if on { ACID_HOT } else { ACID });
            p.text(c + vec2(0.0, rad + 9.0), Align2::CENTER_CENTER, t, body(12.0), if on { ACID_HOT } else { DIM });
        };
        let trig = |x: f32, v: f32, t: &str| {
            let q = Rect::from_center_size(pos2(x, cy - 7.0), vec2(13.0, 50.0));
            art::well(p, q, 0.0);
            p.rect_filled(q.shrink(2.0).with_min_y(q.bottom() - 2.0 - (q.height() - 4.0) * v.clamp(0.0, 1.0)), 0.0, ACID);
            p.text(pos2(x, cy + 27.0), Align2::CENTER_CENTER, t, body(12.0), if v > 0.0 { ACID_HOT } else { DIM });
        };
        use PadButton::*;
        let s = vec2(24.0, 20.0);
        trig(x + 8.0, ax(PadAxis::LT), "LT");
        key(pos2(x + 38.0, cy), vec2(26.0, 20.0), "LB", on(LB), ACID);
        stick(pos2(x + 84.0, cy - 7.0), vec2(ax(PadAxis::LX), ax(PadAxis::LY)), "LEFT", on(LS));
        x += 148.0;
        for (b, d, t) in [(DUp, vec2(0.0, -1.0), "U"), (DDown, vec2(0.0, 1.0), "D"), (DLeft, vec2(-1.0, 0.0), "L"), (DRight, vec2(1.0, 0.0), "R")] { key(pos2(x, cy) + d * vec2(23.0, 23.0), vec2(21.0, 20.0), t, on(b), ACID); }
        x += 66.0;
        for (i, (b, t)) in [(Back, "BACK"), (Guide, "GUIDE"), (Start, "START")].into_iter().enumerate() { key(pos2(x, cy + (i as f32 - 1.0) * 24.0), vec2(48.0, 20.0), t, on(b), ACID); }
        x += 66.0;
        for (b, d, t, c) in [(Y, vec2(0.0, -1.0), "Y", AMBER), (A, vec2(0.0, 1.0), "A", ACID), (X, vec2(-1.0, 0.0), "X", Color32::from_rgb(90, 170, 255)), (B, vec2(1.0, 0.0), "B", RED)] { key(pos2(x, cy) + d * 24.0, s, t, on(b), c); }
        stick(pos2(x + 68.0, cy - 7.0), vec2(ax(PadAxis::RX), ax(PadAxis::RY)), "RIGHT", on(RS));
        key(pos2(x + 114.0, cy), vec2(26.0, 20.0), "RB", on(RB), ACID);
        trig(x + 144.0, ax(PadAxis::RT), "RT");
        x += 166.0;
        p.vline(x, r.shrink(10.0).y_range(), Stroke::new(1.0, MOSS));
        // Mouse at the right edge, held keys in between
        let m = pos2(r.right() - 60.0, cy);
        let bx = Rect::from_center_size(m, vec2(38.0, 56.0));
        for (b, q) in [(MouseButton::Left, Rect::from_min_size(bx.min, vec2(18.0, 24.0))), (MouseButton::Right, Rect::from_min_size(bx.min + vec2(20.0, 0.0), vec2(18.0, 24.0)))] {
            let on = f.mouse_buttons.contains(&b);
            let c = if b == MouseButton::Left { [8.0, 0.0, 0.0, 0.0] } else { [0.0, 8.0, 0.0, 0.0] };
            art::grad(p, &art::chamfer(q, c), if on { ACID } else { Color32::from_rgb(34, 46, 26) }, if on { MOSS } else { Color32::from_rgb(14, 20, 10) });
            art::outline(p, art::chamfer(q, c), Stroke::new(1.0, MOSS));
        }
        let low = art::chamfer(bx.with_min_y(bx.top() + 26.0), [0.0, 0.0, 10.0, 10.0]);
        art::grad(p, &low, Color32::from_rgb(24, 34, 18), Color32::from_rgb(10, 15, 7));
        art::outline(p, low, Stroke::new(1.0, MOSS));
        let v = self.mouse / 8.0;
        let v = if v.length() > 1.0 { v.normalized() } else { v };
        if v.length() > 0.02 { p.arrow(m + vec2(0.0, 12.0), v * 30.0, Stroke::new(2.0, ACID_HOT)); }
        if f.mouse_buttons.contains(&MouseButton::Middle) || f.wheel != 0 { p.rect_filled(Rect::from_center_size(bx.min + vec2(19.0, 12.0), vec2(5.0, 14.0)), 0.0, AMBER); }
        for (i, b) in [MouseButton::Forward, MouseButton::Back].into_iter().enumerate() { p.rect_filled(Rect::from_min_size(bx.min + vec2(-7.0, 26.0 + i as f32 * 12.0), vec2(5.0, 9.0)), 0.0, if f.mouse_buttons.contains(&b) { ACID } else { MOSS }); }
        let end = bx.left() - 18.0;
        p.text(pos2(x + 12.0, r.top() + 15.0), Align2::LEFT_CENTER, "KEYS HELD", wide(9.5), DIM);
        let (mut kx, mut ky) = (x + 12.0, r.top() + 27.0);
        for k in &f.keys {
            let g = p.layout_no_wrap(k.label().to_uppercase(), body(13.0), VOID);
            let w = g.size().x + 14.0;
            if kx + w > end { kx = x + 12.0; ky += 27.0; }
            if ky + 22.0 > r.bottom() { break; }
            let q = Rect::from_min_size(pos2(kx, ky), vec2(w, 23.0));
            art::halo(p, q, 10.0, ACID, 0.3);
            art::grad(p, &art::cut(q, 4.0), ACID_HOT, ACID);
            p.galley(Align2::CENTER_CENTER.anchor_size(q.center(), g.size()).min, g, VOID);
            kx += w + 5.0;
        }
        if f.keys.is_empty() { p.text(pos2(x + 12.0, r.top() + 40.0), Align2::LEFT_CENTER, "None", body(14.0), fade(DIM, 0.8)); }
    }

    fn lamp_page(&mut self, ui: &mut Ui, r: Rect) {
        let mut p = self.deck.work.clone();
        let lw = (r.width() * 0.42).clamp(400.0, 540.0);
        let mut test = self.snap.lamp_test;
        panel(ui, r.with_max_x(r.left() + lw), "Lamp control", |ui| {
            caption(ui, "Mode");
            for (m, name, what) in [
                (LampMode::Reactive, "REACTIVE", "Mapped buttons glow, pressed ones go to full, the current gear is lit."),
                (LampMode::AllOn, "ALL ON", "Every lamp at the set brightness."),
                (LampMode::Scan, "SCAN", "A sweep that chases across the panel."),
                (LampMode::Off, "OFF", "Dark cockpit."),
            ] {
                let (q, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
                let on = p.lamp_mode == m;
                resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
                if resp.clicked() { p.lamp_mode = m; }
                let d = ui.painter();
                art::glass(d, q, [10.0, 0.0, 10.0, 0.0], if on { 1.0 } else if resp.hovered() { 0.5 } else { 0.1 });
                art::lamp(d, q.left_center() + vec2(22.0, 0.0), 7.0, ACID, if on { 1.0 } else { 0.0 });
                d.text(q.left_center() + vec2(44.0, -10.0), Align2::LEFT_CENTER, name, wide(12.0), if on { ACID_HOT } else { TEXT });
                art::fit_text(d, q.left_center() + vec2(44.0, 11.0), Align2::LEFT_CENTER, what, body(14.0), if on { TEXT } else { DIM }, q.width() - 54.0);
                resp.on_hover_cursor(CursorIcon::PointingHand);
            }
            ui.add_space(6.0);
            caption(ui, "Brightness");
            let mut b = p.lamp_brightness as f32;
            if slider(ui, "Level", &mut b, 0.0, 15.0, |v| format!("{v:.0} / 15")) { p.lamp_brightness = b.round() as u8; }
            ui.add_space(6.0);
            caption(ui, "Test");
            check(ui, "Light every lamp at full power", &mut test);
            para(ui, "Mode and brightness are saved with the profile. The test is not.", DIM);
        });
        if test != self.snap.lamp_test { self.shared.lock().unwrap().lamp_test = test; }
        if p != self.deck.work { self.deck.commit(p); }
        let q = r.with_min_x(r.left() + lw + 12.0);
        panel(ui, q, "Lamp board", |ui| {
            // All 38 lamps in wire order, as on a service panel.
            let names: Vec<String> = Button::ALL.iter().filter(|b| b.lamp().is_some()).map(|b| b.label().to_string()).chain(["Gear R".into(), "Gear N".into()]).chain((1..=5).map(|g| format!("Gear {g}"))).collect();
            let mut lit = [0u8; 38];
            for (i, b) in Button::ALL.iter().filter_map(|b| b.lamp()).enumerate() { lit[i] = self.lamps.0[b]; }
            for (i, g) in GEARS.iter().enumerate() { lit[30 + i] = self.lamps.0[Lamps::gear(*g).unwrap()]; }
            let a = ui.available_rect_before_wrap();
            let cols = if a.width() < 660.0 { 4usize } else { 5 };
            let rows = names.len().div_ceil(cols);
            let (cw, ch) = (a.width() / cols as f32, (a.height() / rows as f32).min(66.0));
            for (i, n) in names.iter().enumerate() {
                let c = Rect::from_min_size(a.min + vec2((i % cols) as f32 * cw, (i / cols) as f32 * ch), vec2(cw, ch)).shrink(3.0);
                let v = lit[i] as f32 / 15.0;
                let col = if i >= 30 { AMBER } else { ACID };
                let d = ui.painter();
                art::well(d, c, 6.0);
                art::lamp(d, c.left_center() + vec2(15.0, 0.0), 6.0, col, v);
                art::fit_text(d, c.left_center() + vec2(29.0, 0.0), Align2::LEFT_CENTER, n, body(13.0), if v > 0.0 { TEXT } else { DIM }, c.width() - 32.0);
            }
        });
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(ask) = self.ask.clone() else { return };
        let (title, text) = match &ask {
            Ask::Unsaved(_) => ("Unsaved changes", format!("\"{}\" has changes that are not on disk yet.", self.deck.work.name)),
            Ask::Delete(n) => ("Delete profile", format!("Delete \"{n}\" from disk? This cannot be undone.")),
        };
        // 0 none, 1 cancel, 2 discard or delete, 3 save
        let (pick, close) = modal(ui, &self.tex, "ask", title, vec2(440.0, 170.0), |ui| {
            para(ui, &text, TEXT);
            ui.with_layout(Layout::bottom_up(Align::Max), |ui| ui.horizontal(|ui| {
                let mut pick = 0;
                if btn(ui, "Cancel", Kind::Plain).clicked() { pick = 1; }
                match ask {
                    Ask::Unsaved(_) => { if btn(ui, "Discard", Kind::Danger).clicked() { pick = 2; } if btn(ui, "Save", Kind::Go).clicked() { pick = 3; } }
                    Ask::Delete(_) => if btn(ui, "Delete", Kind::Danger).clicked() { pick = 2; }
                }
                pick
            }).inner).inner
        });
        if pick == 0 && !close { return; }
        self.ask = None;
        if pick < 2 { return; }
        match ask {
            Ask::Delete(n) => self.delete(&n),
            Ask::Unsaved(next) => {
                if pick == 3 && !self.save() { return; }
                if pick == 2 { self.deck.revert(); }
                match next {
                    Next::Activate(n) => self.activate(&n),
                    Next::Close => { self.closing = true; ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
                }
            }
        }
    }

    /// Power-up sequence over the finished cockpit.
    fn boot(&mut self, ui: &mut Ui, r: Rect) {
        let t = self.boot;
        if ui.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) { self.boot = BOOT; }
        let k = 1.0 - ((t - (BOOT - 0.45)) / 0.45).clamp(0.0, 1.0);
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("boot"))).with_clip_rect(r);
        // Two shutters part over the finished cockpit.
        let h = r.height() / 2.0 * k;
        let (a, b) = (r.with_max_y(r.top() + h), r.with_min_y(r.bottom() - h));
        for (s, edge) in [(a, a.bottom()), (b, b.top())] {
            p.rect_filled(s, 0.0, Color32::from_rgb(3, 6, 3));
            art::ribs(&p, s, 6.0, 0.05);
            p.hline(s.x_range(), edge, Stroke::new(2.0, ACID));
            art::halo(&p, Rect::from_x_y_ranges(s.x_range(), edge - 1.0..=edge + 1.0), 24.0, ACID, 0.5);
        }
        if k < 1.0 { return; }
        let c = r.center();
        let heat = (t / 1.0).clamp(0.0, 1.0);
        // The core sits in the seam like a lock.
        p.circle_filled(c, 112.0, Color32::from_rgb(3, 6, 3));
        p.circle_stroke(c, 112.0, Stroke::new(2.0, ACID));
        art::core(&p, c, 80.0 + 14.0 * heat, self.t, heat * heat, ACID);
        art::lit_text(&p, c + vec2(0.0, 150.0), Align2::CENTER_CENTER, "VT-LINK", wide(34.0), fade(ACID_HOT, heat));
        for (i, s) in ["MAIN POWER", "CONTROL BUS", "LAMP DRIVER", "OUTPUT GUARD LOCKED"].iter().enumerate() {
            let at = 0.25 + i as f32 * 0.26;
            if t < at { continue; }
            let y = c.y + 196.0 + i as f32 * 22.0;
            p.text(pos2(c.x - 110.0, y), Align2::LEFT_CENTER, *s, body(15.0), TEXT);
            art::lamp(&p, pos2(c.x + 104.0, y), 5.0, if i == 3 { AMBER } else { ACID }, 1.0);
        }
        self.tex.scanlines(&p, r);
    }

    fn schedule(&self, ctx: &Context) {
        let (hidden, moving) = ctx.input(|i| (i.viewport().visible() == Some(false), i.pointer.velocity() != Vec2::ZERO || i.pointer.any_down()));
        let busy = moving || self.boot < BOOT || self.snap.armed || self.sim.is_some() || self.listen.is_some() || self.calv.running()
            || self.last_active.elapsed() < Duration::from_secs(2) || self.t < self.guard_until;
        ctx.request_repaint_after(Duration::from_millis(if hidden { 500 } else if busy { 16 } else { 50 }));
    }
}

impl eframe::App for VtApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] { VOID.to_normalized_gamma_f32() }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.t += dt;
        self.boot += dt;
        self.sync_in();
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.deck.dirty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask = Some(Ask::Unsaved(Next::Close));
        }
        if let Some(base) = &self.listen && let Some(s) = detect(base, &self.snap.input) { self.sel = Some(s); self.listen = None; }

        let all = ui.max_rect();
        let core = if self.page == Page::Profiles { pos2(all.left() + 160.0, all.top() + 290.0) } else { pos2(all.center().x - 150.0, all.center().y) };
        art::backdrop(ui.painter(), all, core, self.t);
        let head = all.with_max_y(all.top() + 74.0);
        let nav = Rect::from_min_size(head.left_bottom() + vec2(0.0, 1.0), vec2(all.width(), 42.0));
        self.header(ui, head);
        self.nav(ui, nav);
        let below = all.with_min_y(nav.bottom() + 1.0);
        let used = self.bulletins(ui, below);
        let page = Rect::from_min_max(pos2(all.left() + 12.0, below.top() + used + 11.0), all.max - vec2(12.0, 12.0));
        match self.page {
            Page::Cockpit => {
                let ew = (page.width() * 0.295).clamp(334.0, 420.0);
                let left = page.with_max_x(page.right() - ew - 13.0);
                // Short on height (fault lines on a small window): the controller keeps its size, the monitor goes.
                let room = page.height() >= 540.0;
                let mon = left.with_min_y(left.bottom() - 90.0);
                let view = if room { left.with_max_y(mon.top() - 10.0) } else { left };
                let mut c = Cockpit { tex: &self.tex, t: self.t, input: &self.snap.input, profile: &self.deck.work, lamps: &self.lamps, sel: self.sel, sim: self.sim.as_mut(), picked: None };
                c.show(ui, view);
                if let Some(s) = c.picked { self.sel = Some(s); self.listen = None; }
                if room { self.monitor(ui, mon); }
                self.editor(ui, page.with_min_x(page.right() - ew));
            }
            Page::Profiles => self.profiles(ui, page),
            Page::Calibration => self.calibration(ui, page),
            Page::Lamps => self.lamp_page(ui, page),
        }
        self.pick(ui);
        self.dialogs(ui);
        if self.snap.armed {
            let k = 0.55 + 0.45 * (self.t * 4.5).sin();
            art::rect_line(ui.painter(), all, 3.0, fade(RED, 0.55 + 0.45 * k));
        }
        self.tex.scanlines(ui.painter(), all);
        if self.boot < BOOT { self.boot(ui, all); }
        self.sync_out();
        self.schedule(&ctx);
    }
    fn on_exit(&mut self) {
        let mut s = self.shared.lock().unwrap();
        s.sim = None;
        s.lamp_test = false;
        s.armed = false;
    }
}
