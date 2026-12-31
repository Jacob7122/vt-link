//! The controller itself, drawn live. Every control can be clicked to select it
//! and, with the simulator on, operated with the mouse.
use crate::{art::{self, Tex}, edit::*, theme::*};
use eframe::egui::{self, Align2, Color32, CursorIcon, Painter, Pos2, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use std::f32::consts::{PI, TAU};
use vt_core::{model::*, profile::*};

/// Mouse-driven stand-in for the hardware.
#[derive(Clone, Default)]
pub struct Sim { pub state: InputState, latched: u64 }
impl Sim {
    pub fn new() -> Self { Self { state: InputState { gear: -1, ..Default::default() }, latched: 0 } }
    fn button(&mut self, b: Button, r: &Response) {
        if b.is_toggle() { if r.clicked() { self.state.set(b, !self.state.pressed(b)); } return; }
        if r.secondary_clicked() { self.latched ^= 1 << b.index(); }
        self.state.set(b, r.is_pointer_button_down_on() && !r.ctx.input(|i| i.pointer.secondary_down()) || self.latched >> b.index() & 1 == 1);
    }
    fn axis(&mut self, a: Axis, v: f32) {
        let c = Calibration::default().axes[a.index()];
        let v = v.clamp(if a.is_pedal() { 0.0 } else { -1.0 }, 1.0);
        self.state.axes[a.index()] = v;
        self.state.raw[a.index()] = c.center + (v * if v >= 0.0 { c.max - c.center } else { c.center - c.min } as f32) as i32;
    }
    fn tuner(&mut self, d: i32) { self.state.tuner = (self.state.tuner as i32 + d).rem_euclid(16) as u8; }
}

pub struct Cockpit<'a> {
    pub tex: &'a Tex,
    pub t: f32,
    pub input: &'a InputState,
    pub profile: &'a Profile,
    pub lamps: &'a Lamps,
    pub sel: Option<Sel>,
    pub sim: Option<&'a mut Sim>,
    pub picked: Option<Sel>,
}

/// Engraved legend and lamp colour.
fn face(b: Button) -> (&'static str, Color32) {
    use Button::*;
    let green = Color32::from_rgb(140, 235, 30);
    let orange = Color32::from_rgb(255, 140, 28);
    match b {
        MonitorOpenClose => ("OPEN\nCLOSE", green), MonitorMapZoom => ("MAP\nZOOM", green), MonitorModeSelect => ("MODE\nSELECT", green), MonitorSubMonitor => ("SUB\nMONITOR", green),
        ZoomIn => ("IN", green), ZoomOut => ("OUT", green),
        F1 => ("F1", green), F2 => ("F2", green), F3 => ("F3", green),
        WeaponMain => ("MAIN", orange), WeaponSub => ("SUB", orange), MagazineChange => ("MAG\nCHANGE", orange),
        Fss => ("F.S.S.", green), Manipulator => ("MANIP-\nULATOR", green), LineColorChange => ("LINE\nCOLOR", green),
        Washing => ("WASHING", AMBER), Extinguisher => ("EXTIN-\nGUISHER", AMBER), Chaff => ("CHAFF", AMBER),
        TankDetach => ("TANK\nDETACH", AMBER), Override => ("OVER-\nRIDE", AMBER), NightScope => ("NIGHT\nSCOPE", green),
        Eject => ("EJECT", RED), CockpitHatch => ("COCKPIT\nHATCH", AMBER), Ignition => ("IGNITION", AMBER), Start => ("START", RED),
        Comm1 => ("1", orange), Comm2 => ("2", orange), Comm3 => ("3", orange), Comm4 => ("4", orange), Comm5 => ("5", orange),
        RightJoyMainWeapon => ("MAIN\nWEAPON", RED), RightJoyFire => ("TRIGGER", RED), RightJoyLockOn => ("LOCK-ON", orange),
        LeftJoySightChange => ("SIGHT", green),
        ToggleFilter => ("FILTER", green), ToggleOxygen => ("OXYGEN", green), ToggleFuel => ("FUEL", green), ToggleBuffer => ("BUFFER", green), ToggleVtLocation => ("VT LOC", green),
    }
}

impl Cockpit<'_> {
    pub fn show(&mut self, ui: &mut Ui, r: Rect) {
        let gap = 9.0;
        let deck = r.with_max_y(r.top() + (r.height() * 0.80).round());
        let x1 = r.left() + (r.width() * 0.265).round();
        let x2 = r.left() + (r.width() * 0.75).round();
        let left = deck.with_max_x(x1);
        let mid = Rect::from_x_y_ranges(x1 + gap..=x2 - gap, deck.y_range());
        let right = deck.with_min_x(x2);
        // Bolted bridges between the three blocks.
        for x in [x1, x2 - gap] {
            for y in [0.16, 0.80] {
                let b = Rect::from_center_size(pos2(x + gap / 2.0, deck.top() + deck.height() * y), vec2(gap + 26.0, 40.0));
                art::plate(ui.painter(), self.tex, b, [0.0; 4], Color32::from_rgb(50, 57, 48), Color32::from_rgb(18, 22, 17));
            }
        }
        self.block(ui.painter(), left, [26.0, 0.0, 0.0, 18.0]);
        self.block(ui.painter(), mid, [12.0; 4]);
        self.block(ui.painter(), right, [0.0, 26.0, 18.0, 0.0]);
        self.left(ui, left.shrink2(vec2(13.0, 12.0)));
        self.centre(ui, mid.shrink2(vec2(12.0, 10.0)));
        self.right(ui, right.shrink2(vec2(13.0, 12.0)));
        self.pedals(ui, r.with_min_y(deck.bottom() + 8.0));
    }

    fn block(&self, p: &Painter, r: Rect, cuts: [f32; 4]) {
        art::shadow(p, r, 26.0, 0.8);
        art::plate(p, self.tex, r, cuts, METAL_HI, METAL_LO);
        art::outline(p, art::chamfer(r.expand(1.0), cuts), Stroke::new(1.0, Color32::from_rgb(4, 6, 4)));
        // Machined seam inside the edge.
        let q = r.shrink(5.0);
        let c = cuts.map(|c| (c - 2.0f32).max(0.0));
        art::outline(p, art::chamfer(q, c), Stroke::new(1.0, Color32::from_black_alpha(150)));
        art::outline(p, art::chamfer(q.translate(vec2(0.0, 1.0)), c), Stroke::new(1.0, light(STENCIL, 0.09)));
    }
    fn caption(&self, p: &Painter, r: Rect, s: &str) {
        let y = r.top() + 6.0;
        let t = p.text(pos2(r.left() + 1.0, y), Align2::LEFT_CENTER, s, wide(9.5), STENCIL);
        for (dy, c) in [(0.0, Color32::from_black_alpha(170)), (1.0, light(STENCIL, 0.16))] { p.hline(t.right() + 6.0..=r.right() - 1.0, y + dy, Stroke::new(1.0, c)); }
    }
    fn lamp(&self, i: Option<usize>) -> f32 { i.map_or(0.0, |i| self.lamps.0[i] as f32 / 15.0) }

    /// Shared click, select, tooltip and accessibility handling.
    fn hit(&mut self, ui: &Ui, r: Rect, sel: Sel, key: &str) -> Response {
        let resp = ui.interact(r, egui::Id::unique(("ctl", key, format!("{sel:?}"))), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, self.sel == Some(sel), sel.title()));
        if resp.clicked() || resp.drag_started() { self.picked = Some(sel); }
        let list: Vec<String> = sel.bindings(self.profile).iter().map(|i| long(&self.profile.bindings[*i].target)).collect();
        resp.on_hover_ui(|ui| {
            ui.label(egui::RichText::new(sel.title()).color(ACID));
            ui.label(if list.is_empty() { "Not mapped".into() } else { list.join(", ") });
        })
    }
    /// LCD strip with what a control is mapped to.
    fn strip(&self, p: &Painter, r: Rect, sel: Sel) {
        p.rect_filled(r, 0.0, Color32::from_rgb(3, 8, 2));
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, light(STENCIL, 0.20)));
        self.tag(p, r.center(), Align2::CENTER_CENTER, sel, r.width() - 3.0);
    }
    fn tag(&self, p: &Painter, at: Pos2, al: Align2, sel: Sel, w: f32) {
        let s = tag(self.profile, sel);
        if s.is_empty() { p.text(at, al, "--", body(12.0), fade(MOSS, 0.9)); } else { art::fit_text(p, at, al, &s, body(art::fit_size(p, &s, 12.5, w)), ACID, w); }
    }

    fn push(&mut self, ui: &mut Ui, cell: Rect, b: Button) {
        let sel = Sel::Button(b);
        let resp = self.hit(ui, cell, sel, "b");
        if let Some(s) = &mut self.sim { s.button(b, &resp); }
        let (mut legend, tint) = face(b);
        let down = self.input.pressed(b);
        let glow = if down { 1.0 } else { self.lamp(b.lamp()) };
        let hv = ui.ctx().animate_bool(resp.id, resp.hovered());
        let p = ui.painter();
        let lens = cell.with_max_y(cell.bottom() - 17.0);
        // Bezel, then the lens sitting in it.
        art::grad(p, &art::cut(lens, 4.0), Color32::from_rgb(6, 8, 6), Color32::from_rgb(20, 24, 19));
        art::bevel(p, &art::cut(lens, 4.0), 0.10, 0.5, 1.0);
        // Lamps read as brighter than they measure.
        let fill = glow.powf(1.7);
        let l = lens.shrink(3.0).translate(vec2(0.0, if down { 1.0 } else { 0.0 }));
        let pts = art::cut(l, 3.0);
        art::halo(p, l, 16.0, tint, 0.34 * glow);
        let off = mix(Color32::from_rgb(34, 40, 32), tint, 0.10 + 0.06 * hv);
        art::grad(p, &pts, mix(mix(off, Color32::WHITE, 0.10), tint, fill * 0.95), mix(mix(off, VOID, 0.45), mix(tint, VOID, 0.35), fill));
        if glow > 0.02 { art::glow(p, l.center(), l.size() * 0.62, mix(tint, Color32::WHITE, 0.4), fill * 0.36); }
        p.line_segment([l.left_top() + vec2(4.0, 1.0), l.right_top() + vec2(-1.0, 1.0)], Stroke::new(1.0, light(Color32::WHITE, 0.20 + 0.25 * glow)));
        if hv > 0.0 { art::outline(p, pts, Stroke::new(1.0, fade(ACID_HOT, hv * 0.8))); }
        // Too low for two lines: the first one has to do.
        if l.height() < 25.0 { legend = legend.split(['-', '\n']).next().unwrap_or(legend); }
        let fs = art::fit_size(p, legend, (l.width() * 0.22).clamp(12.5, 16.0), l.width() - 3.0);
        let two = legend.contains('\n') && l.height() < fs * 2.4;
        let ink = if glow > 0.55 { Color32::from_rgb(10, 12, 4) } else { mix(Color32::from_rgb(226, 232, 216), tint, 0.18) };
        let f = if b == Button::Start { wide((l.width() * 0.13).clamp(12.0, 18.0)) } else { body(if two { fs.min(l.height() / 2.45) } else { fs }) };
        let g = p.layout_job(egui::text::LayoutJob { halign: egui::Align::Center, ..egui::text::LayoutJob::simple(legend.into(), f, ink, f32::INFINITY) });
        p.galley(pos2(l.center().x, l.center().y - g.size().y / 2.0), g, ink);
        self.strip(p, Rect::from_min_max(pos2(cell.left(), cell.bottom() - 16.0), cell.max), sel);
        if self.sel == Some(sel) { art::frame_sel(p, cell, self.t); }
    }
    fn group(&mut self, ui: &mut Ui, r: Rect, name: &str, bs: &[Button]) {
        self.caption(ui.painter(), r, name);
        let r = r.with_min_y(r.top() + 14.0);
        let gap = 5.0;
        let w = (r.width() - gap * (bs.len() - 1) as f32) / bs.len() as f32;
        for (i, b) in bs.iter().enumerate() { self.push(ui, Rect::from_min_size(r.min + vec2(i as f32 * (w + gap), 0.0), vec2(w, r.height())), *b); }
    }

    fn centre(&mut self, ui: &mut Ui, r: Rect) {
        use Button::*;
        let (gx, gy) = (10.0, 5.0);
        let rh = (r.height() - gy * 4.0) / 5.0;
        let row = |i: usize, a: f32, b: f32| {
            let y = r.top() + i as f32 * (rh + gy);
            Rect::from_min_max(pos2(r.left() + r.width() * a + if a > 0.0 { gx / 2.0 } else { 0.0 }, y), pos2(r.left() + r.width() * b - if b < 1.0 { gx / 2.0 } else { 0.0 }, y + rh))
        };
        self.group(ui, row(0, 0.0, 0.66), "MULTI MONITOR", &[MonitorOpenClose, MonitorMapZoom, MonitorModeSelect, MonitorSubMonitor]);
        self.group(ui, row(0, 0.66, 1.0), "MAIN ZOOM", &[ZoomIn, ZoomOut]);
        self.group(ui, row(1, 0.0, 0.5), "FUNCTION", &[F1, F2, F3]);
        self.group(ui, row(1, 0.5, 1.0), "WEAPON CONTROL", &[WeaponMain, WeaponSub, MagazineChange]);
        self.group(ui, row(2, 0.0, 0.5), "AIM / ARM", &[Fss, Manipulator, LineColorChange]);
        self.group(ui, row(2, 0.5, 1.0), "DEFENCE", &[Washing, Extinguisher, Chaff]);
        self.group(ui, row(3, 0.0, 0.5), "VT SYSTEMS", &[TankDetach, Override, NightScope]);
        // Start area: eject lives under a hazard-framed cover.
        let s = row(3, 0.5, 1.0);
        let ew = (s.width() - 10.0) / 3.0;
        let cover = Rect::from_min_size(s.min, vec2(ew + 2.0, s.height()));
        art::hazard(ui.painter(), cover.expand2(vec2(3.0, 2.0)), 7.0, Color32::from_rgb(214, 160, 20));
        ui.painter().rect_filled(cover.shrink2(vec2(2.0, 3.0)), 0.0, Color32::from_rgb(20, 22, 16));
        self.push(ui, cover.shrink2(vec2(4.0, 5.0)), Eject);
        self.group(ui, s.with_min_x(s.left() + ew + 11.0), "START UP", &[CockpitHatch, Ignition]);
        self.group(ui, row(4, 0.0, 0.66), "COMM", &[Comm1, Comm2, Comm3, Comm4, Comm5]);
        let st = row(4, 0.66, 1.0);
        self.push(ui, st.with_min_y(st.top() + 2.0), Start);
    }

    fn left(&mut self, ui: &mut Ui, r: Rect) {
        use Button::*;
        // Flip switches
        let top = (r.height() * 0.215).max(78.0);
        let w = (r.width() - 10.0) / 5.0;
        for (i, b) in [ToggleFilter, ToggleOxygen, ToggleFuel, ToggleBuffer, ToggleVtLocation].into_iter().enumerate() {
            self.flip(ui, Rect::from_min_size(pos2(r.left() + 10.0 + i as f32 * w, r.top()), vec2(w - 3.0, top)), b);
        }
        let low = r.with_min_y(r.top() + top + 8.0);
        let split = low.left() + low.width() * 0.60;
        let col = low.with_max_x(split - 5.0);
        let lever_h = (col.height() * 0.60).round();
        self.lever(ui, col.with_max_y(col.top() + lever_h));
        self.tuner(ui, col.with_min_y(col.top() + lever_h + 6.0));
        self.shifter(ui, low.with_min_x(split + 5.0));
    }
    fn flip(&mut self, ui: &mut Ui, r: Rect, b: Button) {
        let sel = Sel::Button(b);
        let resp = self.hit(ui, r, sel, "b");
        if let Some(s) = &mut self.sim { s.button(b, &resp); }
        let on = ui.ctx().animate_bool(resp.id.with("on"), self.input.pressed(b));
        let p = ui.painter();
        let brief = match b { Button::ToggleFilter => "FILT", Button::ToggleOxygen => "OXY", Button::ToggleFuel => "FUEL", Button::ToggleBuffer => "BUFF", _ => "VT" };
        let body_r = r.with_max_y(r.bottom() - 32.0);
        let c = body_r.center() + vec2(0.0, 3.0);
        art::lamp(p, pos2(c.x, body_r.top() + 3.0), 2.6, ACID, on);
        p.circle_filled(c, 10.0, Color32::from_rgb(8, 10, 8));
        p.circle_filled(c, 8.5, Color32::from_rgb(84, 92, 80));
        p.circle_filled(c, 6.5, Color32::from_rgb(30, 35, 29));
        // Bat handle: short when pointing at you, long when thrown.
        let tip = c + vec2(0.0, 1.0 - 2.0 * on) * (body_r.height() * 0.36);
        let q = [c + vec2(-2.6, 0.0), tip + vec2(-4.2, 0.0), tip + vec2(4.2, 0.0), c + vec2(2.6, 0.0)];
        let mut q = q.to_vec(); if tip.y > c.y { q.reverse(); }
        art::grad(p, &q, Color32::from_rgb(206, 214, 196), Color32::from_rgb(120, 130, 112));
        p.circle_filled(tip, 4.6, Color32::from_rgb(196, 206, 186));
        p.circle_filled(tip - vec2(1.0, 1.4), 2.0, Color32::WHITE);
        art::fit_text(p, pos2(r.center().x, r.bottom() - 25.0), Align2::CENTER_CENTER, if r.width() < 36.0 { brief } else { face(b).0 }, body(12.0), STENCIL, r.width() + 3.0);
        self.strip(p, Rect::from_min_max(pos2(r.left(), r.bottom() - 16.0), r.max), sel);
        if self.sel == Some(sel) { art::frame_sel(p, r, self.t); }
    }
    /// Axis readout: name, mapping and a live bar.
    fn chip(&mut self, ui: &mut Ui, r: Rect, a: Axis, label: &str) {
        let sel = Sel::Axis(a);
        let resp = self.hit(ui, r, sel, "chip");
        let p = ui.painter();
        art::well(p, r, 5.0);
        if resp.hovered() { art::outline(p, art::cut(r, 5.0), Stroke::new(1.0, ACID)); }
        let v = self.input.axis(a);
        let y = r.center().y - 3.0;
        let t = p.text(pos2(r.left() + 6.0, y), Align2::LEFT_CENTER, label, body(12.0), DIM);
        self.tag(p, pos2(r.right() - 5.0, y), Align2::RIGHT_CENTER, sel, r.right() - t.right() - 11.0);
        let bar = Rect::from_min_max(pos2(r.left() + 5.0, r.bottom() - 6.0), pos2(r.right() - 5.0, r.bottom() - 3.0));
        p.rect_filled(bar, 0.0, Color32::from_rgb(28, 44, 16));
        let c = bar.center().x;
        let x = c + v * bar.width() / 2.0;
        p.rect_filled(Rect::from_x_y_ranges(c.min(x)..=c.max(x), bar.y_range()), 0.0, ACID);
        p.vline(c, bar.y_range(), Stroke::new(1.0, STENCIL));
        if self.sel == Some(sel) { art::frame_sel(p, r, self.t); }
    }
    /// Clicking a two-axis stick picks X, clicking again picks Y.
    fn stick_pick(&mut self, x: Axis, y: Axis) { self.picked = Some(Sel::Axis(if self.sel == Some(Sel::Axis(x)) { y } else { x })); }

    fn lever(&mut self, ui: &mut Ui, r: Rect) {
        let chips = r.with_min_y(r.bottom() - 55.0);
        let area = r.with_max_y(chips.top() - 5.0);
        let rad = (area.width() * 0.46).min(area.height() * 0.50);
        let c = area.center();
        let rot = self.input.axis(Axis::Rotation);
        // The ring turns the lever; the middle is the thumb stick.
        let ring = self.hit(ui, Rect::from_center_size(c, Vec2::splat(rad * 2.0)), Sel::Axis(Axis::Rotation), "ring");
        let thumb = self.hit(ui, Rect::from_center_size(c, Vec2::splat(rad * 0.95)), Sel::Button(Button::LeftJoySightChange), "b");
        if let Some(s) = &mut self.sim {
            s.axis(Axis::Rotation, drag(&ring, c, rad * 0.8).map_or(0.0, |d| d.x));
            let d = drag(&thumb, c, rad * 0.45);
            s.axis(Axis::SightX, d.map_or(0.0, |d| d.x));
            s.axis(Axis::SightY, d.map_or(0.0, |d| d.y));
            // A still click pushes the thumb stick, a drag moves it.
            s.button(Button::LeftJoySightChange, &thumb);
            if thumb.dragged() { s.state.set(Button::LeftJoySightChange, false); }
        }
        if thumb.drag_started() { self.stick_pick(Axis::SightX, Axis::SightY); }
        let p = ui.painter();
        gimbal(p, c, rad);
        // Travel scale over the top, lit to the current angle.
        let a0 = -PI / 2.0;
        let a = a0 + rot * 0.9;
        p.line(art::arc(c, rad * 0.93, a0 - 0.9, a0 + 0.9), Stroke::new(3.0, Color32::from_rgb(30, 46, 18)));
        if rot.abs() > 0.02 { p.line(art::arc(c, rad * 0.93, a0.min(a), a0.max(a)), Stroke::new(3.0, ACID)); }
        // Two-handled yoke
        let d = vec2((rot * 0.7).cos(), (rot * 0.7).sin());
        let n = d.rot90();
        for s in [-1.0, 1.0] {
            let quad = |i: f32, o: f32, wi: f32, wo: f32, up: Vec2| { let mut v = vec![c + d * s * i + n * wi + up, c + d * s * o + n * wo + up, c + d * s * o - n * wo + up, c + d * s * i - n * wi + up]; if s < 0.0 { v.reverse(); } v };
            p.add(egui::Shape::convex_polygon(quad(rad * 0.3, rad * 0.98, rad * 0.13, rad * 0.19, vec2(0.0, 5.0)), Color32::from_black_alpha(130), Stroke::NONE));
            art::grad(p, &quad(rad * 0.3, rad * 0.95, rad * 0.12, rad * 0.18, Vec2::ZERO), Color32::from_rgb(92, 102, 86), Color32::from_rgb(28, 33, 26));
            for k in [0.60, 0.69, 0.78, 0.87] { let m = c + d * s * rad * k; p.line_segment([m - n * rad * 0.15, m + n * rad * 0.15], Stroke::new(1.5, Color32::from_black_alpha(170))); }
        }
        p.circle_filled(c, rad * 0.46, Color32::from_rgb(12, 15, 11));
        p.circle_stroke(c, rad * 0.46, Stroke::new(2.0, Color32::from_rgb(82, 92, 76)));
        let pressed = self.input.pressed(Button::LeftJoySightChange);
        let h = c + vec2(self.input.axis(Axis::SightX), self.input.axis(Axis::SightY)) * rad * 0.20;
        p.circle_filled(h + vec2(0.0, 3.0), rad * 0.27, Color32::from_black_alpha(160));
        ball(p, h, rad * 0.26, if pressed { ACID } else { Color32::from_rgb(120, 132, 112) });
        if pressed { art::glow(p, h, Vec2::splat(rad * 0.7), ACID, 0.6); }
        for s in [0.10, 0.16] { p.circle_stroke(h, rad * s, Stroke::new(1.0, Color32::from_black_alpha(130))); }
        if self.sel == Some(Sel::Button(Button::LeftJoySightChange)) { art::frame_sel(p, Rect::from_center_size(c, Vec2::splat(rad * 0.95)), self.t); }
        let half = (r.width() - 4.0) / 2.0;
        let row = |i: f32, j: f32, w: f32| Rect::from_min_size(chips.min + vec2(j * (half + 4.0), i * 28.0), vec2(w, 25.0));
        self.chip(ui, row(0.0, 0.0, r.width()), Axis::Rotation, "ROTATION");
        self.chip(ui, row(1.0, 0.0, half), Axis::SightX, "X");
        self.chip(ui, row(1.0, 1.0, half), Axis::SightY, "Y");
    }

    fn tuner(&mut self, ui: &mut Ui, r: Rect) {
        self.caption(ui.painter(), r, "TUNER");
        let r = r.with_min_y(r.top() + 13.0);
        let foot = r.with_min_y(r.bottom() - 16.0);
        let area = r.with_max_y(foot.top() - 3.0);
        let rad = (area.height() * 0.5).min(area.width() * 0.34);
        let c = area.center();
        let ang = |n: f32| PI + n * TAU / 16.0;
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(rad * 2.0)), egui::Id::unique("tuner"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Tuner Dial"));
        if let Some(q) = resp.interact_pointer_pos() && resp.clicked() {
            let d = q - c;
            let n = if d.length() < rad * 0.5 { self.input.tuner } else { ((d.angle() - PI) / TAU * 16.0).round().rem_euclid(16.0) as u8 };
            self.picked = Some(Sel::Tuner(n));
            if let Some(s) = &mut self.sim { s.state.tuner = n; }
        }
        if resp.hovered() && let Some(s) = &mut self.sim {
            let w = ui.input(|i| i.raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>());
            if w != 0.0 { s.tuner(-w.signum() as i32); }
        }
        let mut arrows = vec![];
        for (dir, x) in [(Dir::Neg, r.left()), (Dir::Pos, r.right())] {
            let s = if dir == Dir::Pos { -1.0 } else { 1.0 };
            let b = Rect::from_center_size(pos2(x + s * area.width() * 0.075, c.y), vec2(area.width() * 0.15, (rad * 1.3).min(44.0)));
            let resp = self.hit(ui, b, Sel::Dial(dir), "dial");
            if resp.clicked() && let Some(s) = &mut self.sim { s.tuner(if dir == Dir::Pos { 1 } else { -1 }); }
            arrows.push((dir, b, s, resp.hovered()));
        }
        let p = ui.painter();
        for (dir, b, s, hov) in arrows {
            let lit = !tag(self.profile, Sel::Dial(dir)).is_empty();
            art::well(p, b, 4.0);
            let m = b.center();
            let col = if hov { ACID_HOT } else if lit { ACID } else { fade(DIM, 0.6) };
            p.add(egui::Shape::convex_polygon(if s > 0.0 { vec![m + vec2(-4.0, 0.0), m + vec2(4.0, -6.0), m + vec2(4.0, 6.0)] } else { vec![m + vec2(4.0, 0.0), m + vec2(-4.0, 6.0), m + vec2(-4.0, -6.0)] }, col, Stroke::NONE));
            if self.sel == Some(Sel::Dial(dir)) { art::frame_sel(p, b, self.t); }
        }
        gimbal(p, c, rad);
        for n in 0..16u8 {
            let a = ang(n as f32);
            let d = vec2(a.cos(), a.sin());
            let here = n == self.input.tuner;
            let bound = !tag(self.profile, Sel::Tuner(n)).is_empty();
            let col = if here { AMBER } else if bound { ACID } else { Color32::from_rgb(86, 98, 78) };
            p.line_segment([c + d * rad * 0.78, c + d * rad * if here || bound { 1.0 } else { 0.92 }], Stroke::new(if here || bound { 2.5 } else { 1.5 }, col));
            if self.sel == Some(Sel::Tuner(n)) { p.circle_stroke(c + d * rad * 0.89, 5.0, Stroke::new(1.5, ACID_HOT)); }
        }
        ball(p, c, rad * 0.64, Color32::from_rgb(96, 106, 90));
        for i in 0..24 { let a = i as f32 * TAU / 24.0; let d = vec2(a.cos(), a.sin()); p.line_segment([c + d * rad * 0.56, c + d * rad * 0.64], Stroke::new(1.0, Color32::from_black_alpha(150))); }
        let d = { let a = ang(self.input.tuner as f32); vec2(a.cos(), a.sin()) };
        p.line_segment([c + d * rad * 0.18, c + d * rad * 0.58], Stroke::new(3.0, AMBER));
        art::glow(p, c + d * rad * 0.5, Vec2::splat(rad * 0.35), AMBER, 0.5);
        // The strip follows the selected position, else the current one.
        let show = if let Some(Sel::Tuner(n)) = self.sel { n } else { self.input.tuner };
        p.rect_filled(foot, 0.0, Color32::from_rgb(3, 8, 2));
        let t = p.text(foot.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, format!("POS {show}"), body(12.0), AMBER);
        self.tag(p, foot.right_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, Sel::Tuner(show), foot.right() - t.right() - 10.0);
    }

    fn shifter(&mut self, ui: &mut Ui, r: Rect) {
        art::well(ui.painter(), r, 8.0);
        let q = r.shrink2(vec2(5.0, 6.0));
        let h = q.height() / 9.0;
        let row = |i: usize| Rect::from_min_size(q.min + vec2(0.0, i as f32 * h), vec2(q.width(), h));
        let slot_x = q.left() + 9.0;
        let p = ui.painter();
        let slot = Rect::from_x_y_ranges(slot_x - 5.0..=slot_x + 5.0, row(1).top() + 4.0..=row(7).bottom() - 4.0);
        p.rect_filled(slot.expand(2.0), 4.0, Color32::from_rgb(64, 72, 60));
        p.rect_filled(slot, 3.0, Color32::from_rgb(2, 3, 2));
        for (i, dir) in [(0, Dir::Pos), (8, Dir::Neg)] {
            let sel = Sel::Shift(dir);
            let resp = self.hit(ui, row(i).shrink2(vec2(0.0, 1.0)), sel, "shift");
            if resp.clicked() && let Some(s) = &mut self.sim {
                let at = GEARS.iter().position(|g| *g == s.state.gear).unwrap_or(1) as i32 + if dir == Dir::Pos { 1 } else { -1 };
                s.state.gear = GEARS[at.clamp(0, 6) as usize];
            }
            let p = ui.painter();
            let m = pos2(slot_x, row(i).center().y);
            let up = if dir == Dir::Pos { 1.0 } else { -1.0 };
            let mut tri = vec![m + vec2(0.0, -5.0 * up), m + vec2(6.0 * up, 4.0 * up), m + vec2(-6.0 * up, 4.0 * up)];
            if up < 0.0 { tri.rotate_left(1); }
            p.add(egui::Shape::convex_polygon(tri, if resp.hovered() { ACID_HOT } else { STENCIL }, Stroke::NONE));
            let x = slot_x + 12.0;
            if tag(self.profile, sel).is_empty() { p.text(pos2(x, m.y), Align2::LEFT_CENTER, if up > 0.0 { "SHIFT UP" } else { "SHIFT DN" }, body(12.0), DIM); }
            else { self.tag(p, pos2(x, m.y), Align2::LEFT_CENTER, sel, q.right() - x); }
            if self.sel == Some(sel) { art::frame_sel(p, row(i).shrink(2.0), self.t); }
        }
        for (i, g) in GEARS.iter().rev().enumerate() {
            let sel = Sel::Gear(*g);
            let c = row(i + 1);
            let resp = self.hit(ui, c, sel, "gear");
            if (resp.clicked() || resp.contains_pointer() && ui.input(|i| i.pointer.primary_down())) && let Some(s) = &mut self.sim { s.state.gear = *g; }
            let p = ui.painter();
            let here = self.input.gear == *g;
            let on = if here { 1.0 } else { self.lamp(Lamps::gear(*g)) };
            let tint = if *g == -2 { RED } else { AMBER };
            let sq = Rect::from_center_size(pos2(slot_x + 23.0, c.center().y), vec2(20.0, (h - 5.0).min(24.0)));
            art::halo(p, sq, 12.0, tint, 0.35 * on);
            art::grad(p, &art::cut(sq, 4.0), mix(Color32::from_rgb(40, 45, 36), tint, on), mix(Color32::from_rgb(18, 21, 16), mix(tint, VOID, 0.35), on));
            if resp.hovered() { art::outline(p, art::cut(sq, 4.0), Stroke::new(1.0, ACID_HOT)); }
            p.text(sq.center(), Align2::CENTER_CENTER, gear_name(*g), body(15.0), if on > 0.5 { VOID } else { STENCIL });
            let x = sq.right() + 6.0;
            self.tag(p, pos2(x, c.center().y), Align2::LEFT_CENTER, sel, q.right() - x);
            if self.sel == Some(sel) { art::frame_sel(p, c.shrink(2.0), self.t); }
        }
        if let Some(i) = GEARS.iter().rev().position(|g| *g == self.input.gear) {
            let y = ui.ctx().animate_value_with_time(egui::Id::unique("gearknob"), row(i + 1).center().y - r.top(), 0.08) + r.top();
            let p = ui.painter();
            p.circle_filled(pos2(slot_x, y + 3.0), 9.0, Color32::from_black_alpha(160));
            ball(p, pos2(slot_x, y), 8.5, Color32::from_rgb(170, 180, 160));
        }
    }

    fn right(&mut self, ui: &mut Ui, r: Rect) {
        let foot = (r.height() * 0.19).clamp(62.0, 92.0);
        let chips_h = 56.0;
        let area = r.with_max_y(r.bottom() - foot - chips_h - 8.0);
        let rad = (area.width() * 0.48).min(area.height() * 0.49);
        let c = area.center();
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(rad * 2.0)), egui::Id::unique("aim"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Aiming Stick"));
        if resp.clicked() || resp.drag_started() { self.stick_pick(Axis::AimX, Axis::AimY); }
        if let Some(s) = &mut self.sim {
            // The real one has no springs: it stays where it is dropped.
            let to = if resp.double_clicked() { Some(Vec2::ZERO) } else if resp.dragged() { drag(&resp, c, rad * 0.72) } else { None };
            if let Some(d) = to { s.axis(Axis::AimX, d.x); s.axis(Axis::AimY, d.y); }
        }
        let p = ui.painter();
        gimbal(p, c, rad);
        let v = vec2(self.input.axis(Axis::AimX), self.input.axis(Axis::AimY));
        // Reticle on the plate
        for (k, al) in [(0.34, 0.20), (0.62, 0.26), (0.86, 0.34)] { p.circle_stroke(c, rad * k, Stroke::new(1.0, light(ACID, al))); }
        for i in 0..4 { let a = i as f32 * TAU / 4.0; let d = vec2(a.cos(), a.sin()); p.line_segment([c + d * rad * 0.28, c + d * rad * 0.92], Stroke::new(1.0, light(ACID, 0.4))); }
        for i in 0..36 { let a = i as f32 * TAU / 36.0; let d = vec2(a.cos(), a.sin()); p.line_segment([c + d * rad * 0.88, c + d * rad * 0.92], Stroke::new(1.0, light(ACID, 0.45))); }
        let h = c + v * rad * 0.50;
        self.grip(p, c, h, rad);
        let half = (r.width() - 4.0) / 2.0;
        let cy = r.bottom() - foot - chips_h - 1.0;
        self.caption(ui.painter(), Rect::from_min_size(pos2(r.left(), cy), vec2(r.width(), 14.0)), "AIMING LEVER");
        for (i, (a, l)) in [(Axis::AimX, "X"), (Axis::AimY, "Y")].into_iter().enumerate() {
            self.chip(ui, Rect::from_min_size(pos2(r.left() + i as f32 * (half + 4.0), cy + 17.0), vec2(half, 30.0)), a, l);
        }
        use Button::*;
        let w = (r.width() - 10.0) / 3.0;
        for (i, b) in [RightJoyFire, RightJoyMainWeapon, RightJoyLockOn].into_iter().enumerate() {
            self.push(ui, Rect::from_min_size(pos2(r.left() + i as f32 * (w + 5.0), r.bottom() - foot + 1.0), vec2(w, foot - 2.0)), b);
        }
    }
    /// Flight grip seen from the pilot's seat, leaning towards `h`.
    fn grip(&self, p: &Painter, c: Pos2, h: Pos2, rad: f32) {
        use Button::*;
        // Rubber boot, then the shaft.
        for (k, g) in [(0.30, 22), (0.24, 34), (0.18, 20)] { let m = c + (h - c) * (0.30 - k) * 2.0; p.circle_filled(m, rad * k, Color32::from_rgb(g, g + 3, g - 1)); p.circle_stroke(m, rad * k, Stroke::new(1.0, Color32::from_black_alpha(160))); }
        p.line_segment([c, h], Stroke::new(rad * 0.17, Color32::from_rgb(30, 34, 28)));
        p.line_segment([c - vec2(rad * 0.03, 0.0), h - vec2(rad * 0.03, 0.0)], Stroke::new(rad * 0.04, Color32::from_rgb(108, 118, 100)));
        let s = rad * 0.40;
        let shape = |o: Vec2, k: f32| -> Vec<Pos2> {
            [(-0.52, -1.0), (0.52, -1.0), (0.86, -0.62), (0.80, 0.10), (0.56, 1.02), (0.30, 1.22), (-0.30, 1.22), (-0.56, 1.02), (-0.80, 0.10), (-0.86, -0.62)].iter().map(|(x, y)| h + o + vec2(*x, *y) * s * k).collect()
        };
        p.add(egui::Shape::convex_polygon(shape(vec2(2.0, 8.0), 1.06), Color32::from_black_alpha(140), Stroke::NONE));
        art::grad(p, &shape(Vec2::ZERO, 1.0), Color32::from_rgb(98, 108, 92), Color32::from_rgb(20, 24, 19));
        art::bevel(p, &shape(Vec2::ZERO, 1.0), 0.6, 0.5, 1.5);
        for i in 0..4 { let y = 0.32 + i as f32 * 0.20; let w = 0.60 - i as f32 * 0.07; p.line_segment([h + vec2(-w, y) * s, h + vec2(w, y) * s], Stroke::new(1.6, Color32::from_black_alpha(160))); }
        // The grip's own three controls light up when used.
        for (b, at, k, tint) in [(RightJoyMainWeapon, vec2(-0.30, -0.50), 0.27, RED), (RightJoyLockOn, vec2(0.36, -0.52), 0.20, AMBER), (RightJoyFire, vec2(0.0, 0.03), 0.18, RED)] {
            let on = if self.input.pressed(b) { 1.0 } else { 0.0 };
            let m = h + at * s;
            p.circle_filled(m, s * (k + 0.07), Color32::from_rgb(8, 10, 8));
            ball(p, m, s * k, mix(mix(tint, VOID, 0.45), tint, on));
            art::glow(p, m, Vec2::splat(s * 1.1), tint, on * 0.9);
        }
    }

    fn pedals(&mut self, ui: &mut Ui, r: Rect) {
        self.block(ui.painter(), r, [0.0, 0.0, 26.0, 26.0]);
        let q = r.shrink2(vec2(24.0, 9.0));
        // Readouts sit left and right of the three pedals.
        let side = (r.width() * 0.13).clamp(90.0, 130.0);
        let g = gear_name(self.input.gear);
        for (x, name, val, tint) in [(q.left(), "GEAR", g.to_string(), if self.input.gear == -2 { RED } else { AMBER }), (q.right() - side, "TUNER", format!("{:02}", self.input.tuner), AMBER)] {
            let b = Rect::from_min_size(pos2(x, q.top()), vec2(side, q.height()));
            let p = ui.painter();
            art::well(p, b, 8.0);
            p.text(b.center_top() + vec2(0.0, 11.0), Align2::CENTER_CENTER, name, wide(9.5), DIM);
            art::lit_text(p, b.center() + vec2(0.0, 8.0), Align2::CENTER_CENTER, &val, wide((b.height() * 0.42).min(34.0)), tint);
        }
        let mid = q.shrink2(vec2(side + 12.0, 0.0));
        let w = (mid.width() - 16.0) / 3.0;
        for (i, (a, name)) in [(Axis::PedalLeft, "LEFT"), (Axis::PedalMiddle, "MIDDLE"), (Axis::PedalRight, "RIGHT")].into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(mid.left() + i as f32 * (w + 8.0), mid.top()), vec2(w, mid.height()));
            let sel = Sel::Axis(a);
            let resp = self.hit(ui, b, sel, "pedal");
            if let Some(s) = &mut self.sim {
                let v = if resp.is_pointer_button_down_on() { resp.interact_pointer_pos().map_or(0.0, |q| (q.y - b.top()) / (b.height() * 0.85)) } else { 0.0 };
                s.axis(a, v);
            }
            let v = self.input.axis(a).clamp(0.0, 1.0);
            let p = ui.painter();
            art::well(p, b, 8.0);
            // Tread plate hinged at the bottom: it foreshortens as it goes down.
            let pw = (b.width() * 0.40).min(80.0);
            let f = Rect::from_min_size(b.min + vec2(9.0, 6.0), vec2(pw, b.height() - 12.0));
            let top = f.top() + f.height() * 0.34 * v;
            let inset = pw * (0.03 + 0.11 * v);
            let pts = vec![pos2(f.left() + inset, top), pos2(f.right() - inset, top), pos2(f.right() - pw * 0.05, f.bottom()), pos2(f.left() + pw * 0.05, f.bottom())];
            art::grad(p, &pts, mix(Color32::from_rgb(104, 114, 96), VOID, 0.45 * v), Color32::from_rgb(30, 35, 28));
            art::bevel(p, &pts, 0.6, 0.5, 1.5);
            for k in 1..7 {
                let t = k as f32 / 7.0;
                let y = top + (f.bottom() - top) * t;
                let e = inset + (pw * 0.05 - inset) * t + 4.0;
                p.hline(f.left() + e..=f.right() - e, y, Stroke::new(2.4 - v, Color32::from_black_alpha(190)));
                p.hline(f.left() + e..=f.right() - e, y + 2.0, Stroke::new(1.0, light(STENCIL, 0.14)));
            }
            let x = f.right() + 9.0;
            let tw = b.right() - x - 15.0;
            art::fit_text(p, pos2(x, b.top() + b.height() * 0.22), Align2::LEFT_CENTER, name, body(13.0), STENCIL, tw);
            p.text(pos2(x, b.top() + b.height() * 0.50), Align2::LEFT_CENTER, format!("{:.0}%", v * 100.0), body(17.0), if v > 0.01 { ACID_HOT } else { DIM });
            self.tag(p, pos2(x, b.top() + b.height() * 0.79), Align2::LEFT_CENTER, sel, tw);
            let bar = Rect::from_min_max(pos2(b.right() - 12.0, b.top() + 7.0), pos2(b.right() - 6.0, b.bottom() - 9.0));
            p.rect_filled(bar, 0.0, Color32::from_rgb(28, 44, 16));
            p.rect_filled(bar.with_min_y(bar.bottom() - bar.height() * v), 0.0, ACID);
            if resp.hovered() { art::outline(p, art::cut(b, 8.0), Stroke::new(1.0, ACID)); }
            if self.sel == Some(sel) { art::frame_sel(p, b, self.t); }
        }
    }
}

/// Pointer offset from `c` in units of `r`, clamped to the unit circle, while held.
fn drag(resp: &Response, c: Pos2, r: f32) -> Option<Vec2> {
    if !resp.is_pointer_button_down_on() { return None; }
    let d = (resp.interact_pointer_pos()? - c) / r;
    Some(if d.length() > 1.0 { d.normalized() } else { d })
}
/// Round recess with a bolted steel rim.
fn gimbal(p: &Painter, c: Pos2, r: f32) {
    p.circle_filled(c + vec2(0.0, 1.5), r + 1.5, light(STENCIL, 0.14));
    p.circle_filled(c, r + 1.0, Color32::from_rgb(3, 5, 3));
    p.circle_stroke(c, r * 0.98, Stroke::new(r * 0.05, Color32::from_rgb(40, 47, 38)));
    p.line(art::arc(c, r, PI * 1.1, PI * 1.9), Stroke::new(1.0, light(STENCIL, 0.35)));
    art::glow(p, c, Vec2::splat(r * 0.9), Color32::from_rgb(70, 130, 20), 0.22);
}
/// Lit sphere cap: stacked discs towards the highlight.
fn ball(p: &Painter, c: Pos2, r: f32, col: Color32) {
    for i in 0..5 {
        let k = i as f32 / 5.0;
        p.circle_filled(c - vec2(0.22, 0.30) * r * k, r * (1.0 - k * 0.80), mix(mix(col, VOID, 0.62), mix(col, Color32::WHITE, 0.30), k));
    }
    p.circle_stroke(c, r, Stroke::new(1.0, Color32::from_black_alpha(180)));
}
