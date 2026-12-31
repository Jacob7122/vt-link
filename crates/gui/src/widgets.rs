//! Custom controls. Each paints itself and reports a label for accessibility.
use crate::{art::{self, Tex}, theme::*};
use eframe::egui::{self, Align, Align2, Color32, Layout, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Plain, Go, Warn, Danger }
impl Kind {
    fn color(self) -> Color32 { match self { Kind::Plain => MOSS, Kind::Go => ACID, Kind::Warn => AMBER, Kind::Danger => RED } }
}
/// 0..1 hover animation.
fn hover(ui: &Ui, r: &Response) -> f32 { ui.ctx().animate_bool(r.id.with("hv"), (r.hovered() || r.has_focus()) && r.enabled()) }

pub fn btn(ui: &mut Ui, label: &str, kind: Kind) -> Response { btn_w(ui, label, kind, 0.0) }
pub fn btn_w(ui: &mut Ui, label: &str, kind: Kind, min_w: f32) -> Response {
    let g = ui.painter().layout_no_wrap(label.to_uppercase(), body(14.0), TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2((g.size().x + 24.0).max(min_w), 28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let (h, on, c) = (hover(ui, &resp), ui.is_enabled(), kind.color());
    let p = ui.painter();
    let r = if resp.is_pointer_button_down_on() { r.translate(vec2(0.0, 1.0)) } else { r };
    let pts = art::cut(r, 7.0);
    art::halo(p, r, 12.0, c, 0.22 * h);
    let base = if kind == Kind::Plain { Color32::from_rgb(40, 66, 20) } else { mix(DEEP, c, 0.30) };
    art::grad(p, &pts, mix(base, c, 0.12 + 0.30 * h), mix(base, VOID, 0.62));
    art::outline(p, pts, Stroke::new(1.0, mix(c, ACID_HOT, 0.12 + 0.5 * h)));
    p.line_segment([r.left_top() + vec2(8.0, 1.5), r.right_top() + vec2(-2.0, 1.5)], Stroke::new(1.0, light(ACID_HOT, 0.25)));
    let col = if !on { fade(DIM, 0.7) } else if kind == Kind::Plain { TEXT } else { mix(c, Color32::WHITE, 0.45 + 0.3 * h) };
    p.galley_with_override_text_color(Align2::CENTER_CENTER.anchor_size(r.center(), g.size()).min, g, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
/// Small square button with a drawn cross.
pub fn cross(ui: &mut Ui, label: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let h = hover(ui, &resp);
    let p = ui.painter();
    art::outline(p, art::cut(r.shrink(1.0), 5.0), Stroke::new(1.0, mix(fade(RED, 0.55), RED, h)));
    art::halo(p, r, 10.0, RED, 0.25 * h);
    let q = r.shrink(8.0);
    for s in [[q.left_top(), q.right_bottom()], [q.right_top(), q.left_bottom()]] { p.line_segment(s, Stroke::new(1.8, mix(RED, Color32::WHITE, 0.3 + 0.4 * h))); }
    resp.on_hover_text(label)
}

/// Row of joined options; `lit` marks options that hold something.
pub fn seg<T: PartialEq + Copy>(ui: &mut Ui, val: &mut T, opts: &[(T, &str)], lit: impl Fn(&T) -> bool) -> bool {
    let w = ui.available_width();
    let gap = 3.0;
    let cell = (w - gap * (opts.len() - 1) as f32) / opts.len() as f32;
    let (all, base) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let mut changed = false;
    for (i, (v, label)) in opts.iter().enumerate() {
        let r = Rect::from_min_size(all.min + vec2(i as f32 * (cell + gap), 0.0), vec2(cell, 28.0));
        let resp = ui.interact(r, base.id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let sel = val == v;
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, sel, *label));
        let h = hover(ui, &resp);
        let p = ui.painter();
        let ends = if i == 0 { [6.0, 0.0, 0.0, 0.0] } else if i + 1 == opts.len() { [0.0, 0.0, 6.0, 0.0] } else { [0.0; 4] };
        let pts = art::chamfer(r, ends);
        if sel {
            art::halo(p, r, 10.0, ACID, 0.22);
            art::grad(p, &pts, ACID, Color32::from_rgb(88, 146, 8));
        } else {
            art::grad(p, &pts, mix(Color32::from_rgb(26, 44, 14), MOSS, h * 0.7), Color32::from_rgb(8, 15, 5));
            art::outline(p, pts, Stroke::new(1.0, mix(fade(MOSS, 0.8), ACID, h)));
        }
        art::fit_text(p, r.center(), Align2::CENTER_CENTER, &label.to_uppercase(), body(14.0), if sel { VOID } else { TEXT }, cell - 4.0);
        if lit(v) { p.rect_filled(Rect::from_min_size(r.left_bottom() + vec2(5.0, -4.0), vec2(cell - 10.0, 2.0)), 0.0, if sel { VOID } else { ACID }); }
        if resp.clicked() && !sel { *val = *v; changed = true; }
    }
    changed
}

/// Label, recessed track and value on one line. Arrow keys work when focused.
pub fn slider(ui: &mut Ui, label: &str, v: &mut f32, lo: f32, hi: f32, fmt: impl Fn(f32) -> String) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click_and_drag());
    let old = *v;
    let lw = (r.width() * 0.30).clamp(66.0, 110.0);
    let track = Rect::from_min_max(pos2(r.left() + lw, r.center().y - 4.0), pos2(r.right() - 62.0, r.center().y + 4.0));
    if let Some(p) = resp.interact_pointer_pos() && track.x_range().expand(14.0).contains(ui.input(|i| i.pointer.press_origin()).unwrap_or(p).x) {
        *v = lo + (hi - lo) * ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
    }
    if resp.clicked() { resp.request_focus(); }
    if resp.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let d = ui.input(|i| i.num_presses(egui::Key::ArrowRight) as f32 - i.num_presses(egui::Key::ArrowLeft) as f32);
        *v = (*v + d * (hi - lo) / 50.0).clamp(lo, hi);
    }
    resp.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *v as f64, label));
    let h = hover(ui, &resp);
    let p = ui.painter();
    art::fit_text(p, r.left_center(), Align2::LEFT_CENTER, label, body(14.0), DIM, lw - 6.0);
    art::well(p, track, 3.0);
    let at = |x: f32| track.left() + (x - lo) / (hi - lo) * track.width();
    let zero = at(0f32.clamp(lo, hi));
    let x = at(v.clamp(lo, hi));
    let fill = Rect::from_x_y_ranges(egui::Rangef::new(zero.min(x), zero.max(x)), track.shrink2(vec2(0.0, 2.0)).y_range());
    p.rect_filled(fill, 0.0, fade(ACID, 0.85));
    art::halo(p, fill, 6.0, ACID, 0.18);
    if lo < 0.0 { p.vline(zero, track.y_range().expand(3.0), Stroke::new(1.0, DIM)); }
    let k = Rect::from_center_size(pos2(x, r.center().y), vec2(9.0, 18.0));
    let pts = art::chamfer(k, [2.0; 4]);
    art::grad(p, &pts, mix(Color32::from_rgb(150, 162, 138), ACID_HOT, h), Color32::from_rgb(58, 66, 52));
    p.vline(x, k.shrink(4.0).y_range(), Stroke::new(1.0, VOID));
    art::outline(p, pts, Stroke::new(1.0, VOID));
    p.text(r.right_center(), Align2::RIGHT_CENTER, fmt(*v), body(14.0), TEXT);
    *v != old
}

/// Flip switch with a label.
pub fn check(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    let g = ui.painter().layout_no_wrap(label.into(), body(14.0), TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 44.0, 24.0), Sense::click());
    if resp.clicked() { *on = !*on; }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    let k = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    let s = Rect::from_min_size(r.min + vec2(0.0, 4.0), vec2(34.0, 16.0));
    art::well(p, s, 4.0);
    if k > 0.0 { p.rect_filled(Rect::from_min_size(s.min + vec2(3.0, 5.0), vec2(22.0 * k, 6.0)), 0.0, fade(ACID, k)); }
    let t = Rect::from_min_size(s.min + vec2(1.0 + 18.0 * k, -1.0), vec2(14.0, 18.0));
    let pts = art::chamfer(t, [3.0; 4]);
    art::grad(p, &pts, mix(Color32::from_rgb(130, 140, 120), ACID_HOT, k), Color32::from_rgb(54, 62, 48));
    art::outline(p, pts, Stroke::new(1.0, VOID));
    p.galley(pos2(s.right() + 9.0, r.center().y - g.size().y / 2.0), g, TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub fn field(ui: &mut Ui, s: &mut String, hint: &str, w: f32) -> Response {
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    art::well(ui.painter(), r, 6.0);
    let resp = ui.put(r.shrink2(vec2(9.0, 3.0)), egui::TextEdit::singleline(s).frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new(hint).color(fade(DIM, 0.75))).font(body(15.0)).align(Align2::LEFT_CENTER).desired_width(f32::INFINITY));
    ui.advance_cursor_after_rect(r);
    art::outline(ui.painter(), art::cut(r, 6.0), Stroke::new(1.0, if resp.has_focus() { ACID } else { MOSS }));
    resp
}

/// Section heading: wide caption and a seam running to the edge.
pub fn caption(ui: &mut Ui, s: &str) {
    ui.add_space(2.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 3.0), vec2(3.0, 10.0)), 0.0, ACID);
    let t = p.text(r.left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, s.to_uppercase(), wide(11.0), ACID);
    let x = egui::Rangef::new(t.right() + 8.0, r.right());
    if x.span() > 4.0 {
        p.hline(x, r.center().y, Stroke::new(1.0, Color32::from_black_alpha(180)));
        p.hline(x, r.center().y + 1.0, Stroke::new(1.0, light(ACID, 0.24)));
    }
}
pub fn para(ui: &mut Ui, s: &str, c: Color32) -> Response { ui.add(egui::Label::new(egui::RichText::new(s).color(c)).wrap()) }

/// Ribbed glass panel with a title tab. The closure gets the padded inside.
pub fn panel<R>(ui: &mut Ui, r: Rect, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    art::shadow(ui.painter(), r, 18.0, 0.55);
    art::glass(ui.painter(), r, [16.0, 0.0, 16.0, 0.0], 0.35);
    let mut inner = r.shrink2(vec2(14.0, 12.0));
    if !title.is_empty() {
        let p = ui.painter();
        let bar = Rect::from_min_size(r.min, vec2(r.width(), 30.0));
        art::grad(p, &art::chamfer(bar, [16.0, 0.0, 0.0, 0.0]), fade(ACID, 0.30), fade(ACID, 0.05));
        p.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, fade(ACID, 0.55)));
        p.text(bar.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, title.to_uppercase(), wide(13.0), ACID_HOT);
        for i in 0..5 { let x = bar.right() - 12.0 - i as f32 * 7.0; p.line_segment([pos2(x, bar.top() + 9.0), pos2(x - 5.0, bar.bottom() - 9.0)], Stroke::new(2.0, light(ACID, 0.55 - 0.1 * i as f32))); }
        inner.min.y = bar.bottom() + 10.0;
    }
    at(ui, inner, add)
}
/// Runs `add` in a child limited to `r`, laid out top-down.
pub fn at<R>(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(r.expand(6.0)));
        add(ui)
    }).inner
}
/// Vertical scroll filling what is left.
pub fn scroll<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| { ui.set_max_width(ui.available_width() - 3.0); add(ui) }).inner
}
/// Dimmed modal; returns (result, wants_close).
pub fn modal<R>(ui: &Ui, tex: &Tex, id: &str, title: &str, size: Vec2, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let m = egui::Modal::new(egui::Id::unique(id)).backdrop_color(Color32::from_black_alpha(170)).frame(egui::Frame::NONE).show(ui.ctx(), |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        art::grad(ui.painter(), &art::cut(r, 16.0), Color32::from_rgb(12, 24, 7), Color32::from_rgb(4, 9, 3));
        art::halo(ui.painter(), r, 30.0, ACID, 0.10);
        let out = panel(ui, r, title, add);
        tex.scanlines(ui.painter(), r);
        out
    });
    let close = m.should_close();
    (m.inner, close)
}
