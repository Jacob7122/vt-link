//! Mapping editor for the selected control.
use crate::{app::VtApp, art, edit::*, picker::Picker, theme::*, widgets::*};
use eframe::egui::{self, Align2, Color32, CursorIcon, Rect, Role, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use vt_core::{engine::shape, model::*, profile::*};

pub(crate) fn is_analog(t: &Target) -> bool { matches!(t, Target::PadAxis { .. } | Target::MouseX(_) | Target::MouseY(_)) }

/// Puts `target` on a binding and keeps what still makes sense.
pub(crate) fn retarget(b: &mut Binding, target: Target) {
    b.target = match (b.target, target) {
        (Target::PadAxis { scale, .. }, Target::PadAxis { axis, .. }) if matches!(b.source, Source::Axis(_)) => Target::PadAxis { axis, scale },
        (_, t) => t,
    };
    // A key cannot follow an axis proportionally, so it becomes a zone.
    if let Source::Axis(axis) = b.source && !is_analog(&target) { b.source = Source::AxisZone { axis, dir: Dir::Pos, threshold: 0.5 }; }
}
pub(crate) fn new_binding(source: Source, target: Target) -> Binding {
    let flips = matches!(source, Source::Button(b) if b.is_toggle()) && !is_analog(&target);
    let mut b = Binding { source, target, mode: if flips { Mode::TapOnChange } else { Mode::Hold } };
    retarget(&mut b, target);
    b
}

/// True when the aiming stick turns the view through `a`.
fn turns_view(p: &Profile, a: Axis) -> bool {
    matches!(a, Axis::AimX | Axis::AimY) && p.bindings.iter().any(|b| b.source == Source::Axis(a)
        && matches!(b.target, Target::MouseX(_) | Target::MouseY(_) | Target::PadAxis { axis: PadAxis::RX | PadAxis::RY, .. }))
}
/// The aiming stick does not self-centre, so an axis that starts turning the view
/// with this edit goes to Track. An axis that already did keeps the pilot's choice.
fn auto_track(old: &Profile, new: &mut Profile) -> bool {
    let mut any = false;
    for a in [Axis::AimX, Axis::AimY] {
        let style = &mut new.tuning[a.index()].style;
        if *style != AxisStyle::Position { continue; }
        *style = AxisStyle::Track { edge: EDGE };
        if turns_view(new, a) && !turns_view(old, a) { any = true; } else { new.tuning[a.index()].style = AxisStyle::Position; }
    }
    any
}
const EDGE: f32 = 0.85;

impl VtApp {
    /// Commits a mapping edit to the working copy.
    pub(crate) fn apply(&mut self, mut p: Profile) {
        if auto_track(&self.deck.work, &mut p) {
            self.info("Aim axis set to Track: the stick stays where you leave it, so Position would keep turning the view.");
        }
        self.deck.commit(p);
    }
    pub(crate) fn editor(&mut self, ui: &mut Ui, r: Rect) {
        panel(ui, r, "Mapping", |ui| match self.sel {
            None => self.editor_empty(ui),
            Some(sel) => self.editor_for(ui, sel),
        });
    }
    fn listen_btn(&mut self, ui: &mut Ui, w: f32) {
        let on = self.listen.is_some();
        if btn_w(ui, if on { "Waiting, move or press it" } else { "Press a control to select it" }, if on { Kind::Warn } else if self.sel.is_some() { Kind::Plain } else { Kind::Go }, w).clicked() {
            self.listen = if on { None } else { Some(self.snap.input.clone()) };
        }
    }
    fn editor_empty(&mut self, ui: &mut Ui) {
        let a = ui.available_rect_before_wrap();
        let rad = (a.width() * 0.27).min(a.height() * 0.2);
        let c = pos2(a.center().x, a.top() + rad * 1.55);
        art::core(ui.painter(), c, rad, self.t, 0.8, ACID);
        art::lit_text(ui.painter(), pos2(c.x, c.y + rad * 1.5), Align2::CENTER_CENTER, "SELECT A CONTROL", wide(14.0), ACID_HOT);
        ui.add_space(rad * 3.05 + 26.0);
        ui.vertical_centered(|ui| {
            para(ui, "Click any part of the controller, or press the real thing.", TEXT);
            ui.add_space(8.0);
            self.listen_btn(ui, 250.0);
            ui.add_space(12.0);
            para(ui, "No hardware at hand? Switch on the simulator and use the mouse. Right-click holds a button down.", DIM);
        });
    }

    fn editor_for(&mut self, ui: &mut Ui, sel: Sel) {
        let mut p = self.deck.work.clone();
        let w = ui.available_width();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w - 31.0, 24.0), Sense::hover());
            let t = sel.title().to_uppercase();
            let full = ui.painter().layout_no_wrap(t.clone(), wide(15.0), TEXT).size().x;
            let size = if full > r.width() { (15.0 * r.width() / full).max(11.0) } else { 15.0 };
            art::fit_text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &t, wide(size), ACID_HOT, r.width());
            if cross(ui, "Close").clicked() { self.sel = None; }
        });
        self.listen_btn(ui, w);
        ui.add_space(3.0);
        self.slots(ui, sel, &p);
        let track = matches!(sel, Sel::Axis(a) if p.tuning[a.index()].style != AxisStyle::Position);

        scroll(ui, "edit", |ui| {
            caption(ui, "Bindings");
            let list = sel.bindings(&p);
            if list.is_empty() { para(ui, "Nothing mapped here yet.", DIM); }
            let mut gone = None;
            for i in list {
                ui.push_id(i, |ui| if self.card(ui, &mut p.bindings[i], i, track) { gone = Some(i); });
            }
            if let Some(i) = gone { p.bindings.remove(i); }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let w = ui.available_width();
                if let Sel::Axis(a) = sel {
                    if btn_w(ui, "+ Analog", Kind::Go, (w - 7.0) / 2.0).clicked() { self.picker = Some(Picker::add(Source::Axis(a))); }
                    if btn_w(ui, "+ Digital zone", Kind::Go, (w - 7.0) / 2.0).clicked() { self.picker = Some(Picker::add(Source::AxisZone { axis: a, dir: Dir::Pos, threshold: 0.5 })); }
                } else if btn_w(ui, "+ Add binding", Kind::Go, w).clicked() { self.picker = Some(Picker::add(sel.source())); }
            });
            if let Sel::Axis(a) = sel {
                ui.add_space(6.0);
                let turns = turns_view(&p, a);
                self.tuning(ui, a, &mut p.tuning[a.index()], turns);
            }
        });
        if p != self.deck.work { self.apply(p); }
    }

    /// Sibling slots: X/Y of a stick, gears, tuner positions.
    fn slots(&mut self, ui: &mut Ui, sel: Sel, p: &Profile) {
        let lit = |s: &Sel| !s.bindings(p).is_empty();
        let mut s = sel;
        match sel {
            Sel::Axis(Axis::AimX | Axis::AimY) => { seg(ui, &mut s, &[(Sel::Axis(Axis::AimX), "X axis"), (Sel::Axis(Axis::AimY), "Y axis")], lit); }
            Sel::Axis(Axis::SightX | Axis::SightY) | Sel::Button(Button::LeftJoySightChange) => { seg(ui, &mut s, &[(Sel::Axis(Axis::SightX), "X axis"), (Sel::Axis(Axis::SightY), "Y axis"), (Sel::Button(Button::LeftJoySightChange), "Press")], lit); }
            Sel::Gear(_) | Sel::Shift(_) => {
                let o: Vec<_> = GEARS.iter().map(|g| (Sel::Gear(*g), gear_name(*g))).chain([(Sel::Shift(Dir::Neg), "Dn"), (Sel::Shift(Dir::Pos), "Up")]).collect();
                seg(ui, &mut s, &o, lit);
            }
            Sel::Tuner(_) | Sel::Dial(_) => {
                let n: Vec<String> = (0..16).map(|n| n.to_string()).collect();
                for half in [0..8usize, 8..16] { seg(ui, &mut s, &half.map(|i| (Sel::Tuner(i as u8), n[i].as_str())).collect::<Vec<_>>(), lit); }
                seg(ui, &mut s, &[(Sel::Dial(Dir::Neg), "Turned left"), (Sel::Dial(Dir::Pos), "Turned right")], lit);
            }
            _ => {}
        }
        if s != sel { self.sel = Some(s); }
    }

    /// One binding. Returns true when it should be removed.
    fn card(&mut self, ui: &mut Ui, b: &mut Binding, i: usize, track: bool) -> bool {
        let bg = ui.painter().add(Shape::Noop);
        let mut gone = false;
        let out = egui::Frame::new().inner_margin(9).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            let w = ui.available_width();
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(w - 31.0, 30.0), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Change target {}", long(&b.target))));
                let d = ui.painter();
                art::well(d, r, 6.0);
                art::outline(d, art::cut(r, 6.0), Stroke::new(1.0, if resp.hovered() { ACID_HOT } else { MOSS }));
                let c = d.text(r.right_center() - vec2(9.0, 0.0), Align2::RIGHT_CENTER, "CHANGE", body(13.0), if resp.hovered() { ACID_HOT } else { DIM });
                art::fit_text(d, r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, &long(&b.target).to_uppercase(), body(17.0), ACID, c.left() - r.left() - 18.0);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() { self.picker = Some(Picker::change(i, b.source, &b.target)); }
                gone = cross(ui, "Remove binding").clicked();
            });
            // How an axis drives it
            if let Source::Axis(a) | Source::AxisZone { axis: a, .. } = b.source {
                let thr = if let Source::AxisZone { threshold, .. } = b.source { threshold } else { 0.5 };
                let zone = |dir| Source::AxisZone { axis: a, dir, threshold: thr };
                let mut opts = vec![];
                if is_analog(&b.target) || b.source == Source::Axis(a) { opts.push((Source::Axis(a), "Analog")); }
                if !a.is_pedal() { opts.push((zone(Dir::Neg), zone_name(a, Dir::Neg))); }
                opts.push((zone(Dir::Pos), zone_name(a, Dir::Pos)));
                if opts.len() > 1 { seg(ui, &mut b.source, &opts, |_| false); }
                if let Source::AxisZone { threshold, .. } = &mut b.source { slider(ui, "Triggers at", threshold, 0.05, 1.0, |v| format!("{:.0}%", v * 100.0)); }
            }
            let analog = matches!(b.source, Source::Axis(_));
            match &mut b.target {
                Target::PadAxis { scale, .. } => { slider(ui, if analog { "Scale" } else { "Deflect to" }, scale, -1.0, 1.0, |v| format!("{:+.0}%", v * 100.0)); }
                Target::MouseX(v) | Target::MouseY(v) => {
                    slider(ui, "Speed", v, -4000.0, 4000.0, |v| format!("{v:+.0}"));
                    para(ui, if analog && track { "Pixels from centre to edge of the stick." } else { "Pixels per second at full deflection." }, DIM);
                }
                Target::Wheel(n) => { let mut v = *n as f32; if slider(ui, "Notches", &mut v, -5.0, 5.0, |v| format!("{v:+.0}")) { *n = match v.round() as i32 { 0 => n.signum(), v => v }; } }
                _ => {}
            }
            if !analog {
                let hz = if let Mode::Turbo { hz } = b.mode { hz } else { 10.0 };
                seg(ui, &mut b.mode, &[(Mode::Hold, "Hold"), (Mode::Latch, "Latch"), (Mode::Turbo { hz }, "Turbo"), (Mode::Tap, "Tap"), (Mode::TapOnChange, "On/Off")], |_| false);
                if let Mode::Turbo { hz } = &mut b.mode { slider(ui, "Rate", hz, 1.0, 30.0, |v| format!("{v:.0} Hz")); }
                para(ui, match b.mode {
                    Mode::Hold => "Held for as long as the control is.",
                    Mode::Latch => "Press once to hold it, again to let go.",
                    Mode::Turbo { .. } => "Repeats while the control is held.",
                    Mode::Tap => "One short tap, however long you hold.",
                    Mode::TapOnChange => "One tap when switched on, one when switched off.",
                }, DIM);
            }
        }).response.rect;
        // Plate behind the card, painted into the reserved slot.
        let pts = art::cut(out, 9.0);
        ui.painter().set(bg, Shape::Vec(vec![
            Shape::convex_polygon(pts.clone(), Color32::from_rgba_unmultiplied(9, 18, 5, 215), Stroke::new(1.0, fade(ACID, 0.34))),
            Shape::line_segment([pts[1], pts[2]], Stroke::new(1.5, fade(ACID, 0.7))),
        ]));
        gone
    }

    fn tuning(&mut self, ui: &mut Ui, a: Axis, t: &mut AxisTuning, turns: bool) {
        caption(ui, "Response");
        let mut edge = if let AxisStyle::Track { edge } = t.style { edge } else { EDGE };
        seg(ui, &mut t.style, &[(AxisStyle::Position, "Position"), (AxisStyle::Track { edge }, "Track")], |_| false);
        let track = t.style != AxisStyle::Position;
        para(ui, if track { "Follows movement, like a mouse. For the aiming stick, which stays where you leave it." }
            else { "Follows where the control is. For controls that spring back." }, DIM);
        if turns && !track { para(ui, "WARNING: this stick does not centre itself, so the view keeps turning until you move it back. Track avoids that.", AMBER); }
        let w = ui.available_width();
        let side = (w * 0.46).min(158.0);
        let (all, _) = ui.allocate_exact_size(vec2(w, side), Sense::hover());
        let r = Rect::from_min_size(all.min, vec2(side, side));
        let v = self.snap.input.axis(a);
        let out = shape(a, v, t);
        let ped = a.is_pedal();
        {
            let p = ui.painter();
            art::well(p, r, 8.0);
            let q = r.shrink(8.0);
            let at = |x: f32, y: f32| if ped { pos2(q.left() + x * q.width(), q.bottom() - y * q.height()) } else { pos2(q.center().x + x * q.width() / 2.0, q.center().y - y * q.height() / 2.0) };
            for i in 0..=4 {
                let k = i as f32 / 4.0;
                let c = fade(MOSS, if !ped && i == 2 { 0.9 } else { 0.35 });
                p.vline(q.left() + k * q.width(), q.y_range(), Stroke::new(1.0, c));
                p.hline(q.x_range(), q.top() + k * q.height(), Stroke::new(1.0, c));
            }
            let band = |x0: f32, x1: f32| { p.rect_filled(Rect::from_x_y_ranges(at(x0, 0.0).x..=at(x1, 0.0).x, q.y_range()), 0.0, fade(AMBER, 0.18)); };
            if track {
                // No curve here: show the travel and the zones that keep turning.
                if edge < 1.0 { band(edge, 1.0); if !ped { band(-1.0, -edge); } }
                p.hline(q.x_range(), q.center().y, Stroke::new(2.0, ACID));
                p.text(pos2(q.center().x, q.top() + 12.0), Align2::CENTER_CENTER, "TRAVEL", body(13.0), DIM);
                if edge < 1.0 { p.text(pos2(q.center().x, q.bottom() - 12.0), Align2::CENTER_CENTER, "AMBER KEEPS TURNING", body(12.0), AMBER); }
            } else {
                // Dead travel is shaded.
                let dz = t.deadzone.clamp(0.0, 1.0);
                band(if ped { 0.0 } else { -dz }, dz);
                let line: Vec<_> = (if ped { 0 } else { -48 }..=48).map(|i| { let x = i as f32 / 48.0; at(x, shape(a, x, t)) }).collect();
                p.line(line.clone(), Stroke::new(5.0, light(ACID, 0.18)));
                p.line(line, Stroke::new(2.0, ACID));
            }
            let d = if track { pos2(at(v, 0.0).x, q.center().y) } else { at(v, out) };
            p.vline(d.x, q.y_range(), Stroke::new(1.0, fade(AMBER, 0.5)));
            art::glow(p, d, vec2(14.0, 14.0), AMBER, 0.7);
            p.circle_filled(d, 4.0, AMBER);
        }
        at(ui, all.with_min_x(r.right() + 12.0), |ui| {
            let line = |ui: &mut Ui, n: &str, s: String, c: Color32| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
                ui.painter().text(r.left_top(), Align2::LEFT_TOP, n, body(13.0), DIM);
                ui.painter().text(r.left_top() + vec2(0.0, 15.0), Align2::LEFT_TOP, s, body(20.0), c);
            };
            line(ui, "CONTROL AT", format!("{:+.0}%", v * 100.0), AMBER);
            line(ui, "GAME GETS", if track { "Movement".into() } else { format!("{:+.0}%", out * 100.0) }, ACID);
            check(ui, "Invert", &mut t.invert);
            if btn(ui, "Reset", Kind::Plain).clicked() { *t = AxisTuning { style: t.style, ..Default::default() }; }
        });
        let pc = |v: f32| format!("{:.0}%", v * 100.0);
        ui.add_space(5.0);
        if track {
            if slider(ui, "Edge turn", &mut edge, 0.5, 1.0, |v| if v >= 1.0 { "Off".into() } else { pc(v) }) { t.style = AxisStyle::Track { edge }; }
            para(ui, "Past this point the view keeps turning, faster toward the stop. All the way right is off.", DIM);
        } else {
            slider(ui, "Deadzone", &mut t.deadzone, 0.0, 0.5, pc);
            slider(ui, "Full at", &mut t.saturation, 0.5, 1.0, pc);
            slider(ui, "Curve", &mut t.curve, 0.5, 3.0, |v| format!("{v:.2}"));
            para(ui, "A curve above 1 is finer near the centre.", DIM);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pad(axis: PadAxis, scale: f32) -> Target { Target::PadAxis { axis, scale } }
    #[test]
    fn bindings_start_with_sensible_defaults() {
        let key = Target::Key(Key::V);
        assert_eq!(new_binding(Source::Button(Button::ToggleFuel), key).mode, Mode::TapOnChange);
        assert_eq!(new_binding(Source::Button(Button::Chaff), key).mode, Mode::Hold);
        // Analog cannot drive a key.
        assert!(matches!(new_binding(Source::Axis(Axis::AimX), key).source, Source::AxisZone { axis: Axis::AimX, .. }));
        let mut b = new_binding(Source::Axis(Axis::AimX), pad(PadAxis::RX, -0.4));
        retarget(&mut b, pad(PadAxis::LX, 1.0));
        assert_eq!(b.target, pad(PadAxis::LX, -0.4), "an analog scale survives a change of axis");
    }
    #[test]
    fn aiming_stick_goes_to_track_when_it_starts_turning_the_view() {
        let style = |p: &Profile, a: Axis| p.tuning[a.index()].style;
        let with = |p: &Profile, a: Axis, t: Target| { let mut n = p.clone(); n.bindings.push(new_binding(Source::Axis(a), t)); n };
        let blank = Profile::default();
        for t in [Target::MouseX(900.0), Target::MouseY(900.0), pad(PadAxis::RX, 1.0), pad(PadAxis::RY, 1.0)] {
            let mut n = with(&blank, Axis::AimY, t);
            assert!(auto_track(&blank, &mut n));
            assert_eq!((style(&n, Axis::AimY), style(&n, Axis::AimX)), (AxisStyle::Track { edge: 0.85 }, AxisStyle::Position));
        }
        // A flight stick and every other axis stay as they are.
        for (a, t) in [(Axis::AimX, pad(PadAxis::LX, 1.0)), (Axis::AimX, Target::Key(Key::A)), (Axis::SightX, Target::MouseX(900.0))] {
            let mut n = with(&blank, a, t);
            assert!(!auto_track(&blank, &mut n) && n.tuning == blank.tuning, "{a:?} {t:?}");
        }
        // Retargeting LX to RX counts; choosing Position afterwards sticks, even through another retarget.
        let old = with(&blank, Axis::AimX, pad(PadAxis::LX, 1.0));
        let mut n = old.clone();
        retarget(&mut n.bindings[0], pad(PadAxis::RX, 1.0));
        assert!(auto_track(&old, &mut n));
        let tracked = n.clone();
        n.tuning[Axis::AimX.index()].style = AxisStyle::Position;
        assert!(!auto_track(&tracked, &mut n) && style(&n, Axis::AimX) == AxisStyle::Position);
        let by_hand = n.clone();
        retarget(&mut n.bindings[0], Target::MouseX(900.0));
        assert!(!auto_track(&by_hand, &mut n));
        assert!(turns_view(&n, Axis::AimX), "the warning stays up");
    }
}
