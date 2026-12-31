//! Target picker: gamepad, a full keyboard, mouse, search and key capture.
use crate::{app::VtApp, art, edit::*, editor::{new_binding, retarget}, theme::*, widgets::*};
use eframe::egui::{Align2, Color32, CursorIcon, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use vt_core::profile::*;

#[derive(Clone, Copy, PartialEq)]
enum Tab { Pad, Keys, Mouse }
pub(crate) struct Picker { edit: Option<usize>, source: Source, tab: Tab, search: String, capture: bool }
impl Picker {
    pub fn add(source: Source) -> Self { Self { edit: None, source, tab: Tab::Pad, search: String::new(), capture: false } }
    pub fn change(i: usize, source: Source, now: &Target) -> Self {
        let tab = match now { Target::Key(_) => Tab::Keys, Target::PadButton(_) | Target::PadAxis { .. } => Tab::Pad, _ => Tab::Mouse };
        Self { edit: Some(i), source, tab, search: String::new(), capture: false }
    }
}
const MOUSE_SPEED: f32 = 1200.0;

/// Every target the search can find.
fn all_targets(analog: bool) -> Vec<(String, Target)> {
    let mut v: Vec<(String, Target)> = vec![];
    if !analog { v.extend(PadButton::ALL.iter().map(|b| (format!("Pad {}", b.label()), Target::PadButton(*b)))); }
    v.extend(pad_axes(analog).into_iter().map(|(n, t)| (n.to_string(), t)));
    v.extend(mouse(analog).into_iter().map(|(n, t)| (n.to_string(), t)));
    if !analog { v.extend(Key::ALL.iter().map(|k| (format!("Key {}", k.label()), Target::Key(*k)))); }
    v
}
fn pad_axes(analog: bool) -> Vec<(&'static str, Target)> {
    use PadAxis::*;
    let t = |axis, scale| Target::PadAxis { axis, scale };
    if analog { return PadAxis::ALL.iter().map(|a| (a.label(), t(*a, 1.0))).collect(); }
    vec![("Left Stick Up", t(LY, -1.0)), ("Left Stick Down", t(LY, 1.0)), ("Left Stick Left", t(LX, -1.0)), ("Left Stick Right", t(LX, 1.0)),
        ("Left Trigger", t(LT, 1.0)), ("Right Stick Up", t(RY, -1.0)), ("Right Stick Down", t(RY, 1.0)), ("Right Stick Left", t(RX, -1.0)),
        ("Right Stick Right", t(RX, 1.0)), ("Right Trigger", t(RT, 1.0))]
}
fn mouse(analog: bool) -> Vec<(&'static str, Target)> {
    if analog { return vec![("Mouse Move X", Target::MouseX(MOUSE_SPEED)), ("Mouse Move Y", Target::MouseY(MOUSE_SPEED))]; }
    MouseButton::ALL.iter().map(|b| (b.label(), Target::MouseButton(*b))).chain([("Wheel Up", Target::Wheel(1)), ("Wheel Down", Target::Wheel(-1)),
        ("Mouse Move Left", Target::MouseX(-MOUSE_SPEED)), ("Mouse Move Right", Target::MouseX(MOUSE_SPEED)), ("Mouse Move Up", Target::MouseY(-MOUSE_SPEED)), ("Mouse Move Down", Target::MouseY(MOUSE_SPEED))]).collect()
}
/// Key, x, y, width in key units.
fn board() -> Vec<(Key, f32, f32, f32)> {
    use Key::*;
    let mut v = vec![];
    let mut row = |x0: f32, y: f32, ks: &[(Key, f32)]| { let mut x = x0; for (k, w) in ks { v.push((*k, x, y, *w)); x += w; } };
    row(0.0, 0.0, &[(Escape, 1.0)]);
    row(2.0, 0.0, &[(F1, 1.0), (F2, 1.0), (F3, 1.0), (F4, 1.0)]);
    row(6.5, 0.0, &[(F5, 1.0), (F6, 1.0), (F7, 1.0), (F8, 1.0)]);
    row(11.0, 0.0, &[(F9, 1.0), (F10, 1.0), (F11, 1.0), (F12, 1.0)]);
    row(0.0, 1.3, &[(Grave, 1.0), (Num1, 1.0), (Num2, 1.0), (Num3, 1.0), (Num4, 1.0), (Num5, 1.0), (Num6, 1.0), (Num7, 1.0), (Num8, 1.0), (Num9, 1.0), (Num0, 1.0), (Minus, 1.0), (Equal, 1.0), (Backspace, 2.0)]);
    row(0.0, 2.3, &[(Tab, 1.5), (Q, 1.0), (W, 1.0), (E, 1.0), (R, 1.0), (T, 1.0), (Y, 1.0), (U, 1.0), (I, 1.0), (O, 1.0), (P, 1.0), (LBracket, 1.0), (RBracket, 1.0), (Backslash, 1.5)]);
    row(0.0, 3.3, &[(CapsLock, 1.75), (A, 1.0), (S, 1.0), (D, 1.0), (F, 1.0), (G, 1.0), (H, 1.0), (J, 1.0), (K, 1.0), (L, 1.0), (Semicolon, 1.0), (Apostrophe, 1.0), (Enter, 2.25)]);
    row(0.0, 4.3, &[(LShift, 2.25), (Z, 1.0), (X, 1.0), (C, 1.0), (V, 1.0), (B, 1.0), (N, 1.0), (M, 1.0), (Comma, 1.0), (Period, 1.0), (Slash, 1.0), (RShift, 2.75)]);
    row(0.0, 5.3, &[(LCtrl, 1.75), (LAlt, 1.75), (Space, 8.0), (RAlt, 1.75), (RCtrl, 1.75)]);
    row(15.3, 1.3, &[(Insert, 1.0), (Home, 1.0), (PageUp, 1.0)]);
    row(15.3, 2.3, &[(Delete, 1.0), (End, 1.0), (PageDown, 1.0)]);
    row(16.3, 4.3, &[(Up, 1.0)]);
    row(15.3, 5.3, &[(Left, 1.0), (Down, 1.0), (Right, 1.0)]);
    row(18.6, 1.3, &[(KpDivide, 1.0), (KpMultiply, 1.0), (KpMinus, 1.0), (KpPlus, 1.0)]);
    row(18.6, 2.3, &[(Kp7, 1.0), (Kp8, 1.0), (Kp9, 1.0)]);
    row(18.6, 3.3, &[(Kp4, 1.0), (Kp5, 1.0), (Kp6, 1.0)]);
    row(18.6, 4.3, &[(Kp1, 1.0), (Kp2, 1.0), (Kp3, 1.0)]);
    row(18.6, 5.3, &[(Kp0, 2.0), (KpPeriod, 1.0), (KpEnter, 1.0)]);
    v
}
fn cap(k: Key) -> &'static str {
    use Key::*;
    match k { Backspace => "BKSP", CapsLock => "CAPS", LShift | RShift => "SHIFT", LCtrl | RCtrl => "CTRL", LAlt | RAlt => "ALT", Insert => "INS", Delete => "DEL", PageUp => "PGUP", PageDown => "PGDN", KpEnter => "ENT", Up => "UP", Down => "DN", Left => "LT", Right => "RT", Home => "HOME", End => "END",
        k => k.label().strip_prefix("Num ").unwrap_or(k.label()) }
}
fn keycap(ui: &Ui, r: Rect, label: &str, name: &str) -> bool {
    let resp = ui.interact(r, ui.scope_id().with(("cap", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let h = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let r = r.shrink(1.5);
    art::halo(p, r, 12.0, ACID, 0.3 * h);
    let pts = art::cut(r, 5.0);
    art::grad(p, &pts, mix(Color32::from_rgb(48, 66, 34), ACID, 0.10 + h * 0.75), mix(Color32::from_rgb(14, 22, 9), mix(ACID, VOID, 0.4), h));
    art::outline(p, pts, Stroke::new(1.0, mix(mix(MOSS, ACID, 0.25), ACID_HOT, h)));
    art::fit_text(p, r.center(), Align2::CENTER_CENTER, &label.to_uppercase(), body(14.0), if h > 0.6 { VOID } else { TEXT }, r.width() - 4.0);
    resp.clicked()
}
fn grid(ui: &mut Ui, items: &[(String, Target)], cols: usize, h: f32) -> Option<Target> {
    let mut hit = None;
    let w = ui.available_width() / cols as f32;
    let rows = items.len().div_ceil(cols);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * h), Sense::hover());
    for (i, (n, t)) in items.iter().enumerate() {
        let c = Rect::from_min_size(r.min + vec2((i % cols) as f32 * w, (i / cols) as f32 * h), vec2(w, h));
        if keycap(ui, c, n, n) { hit = Some(*t); }
    }
    hit
}

impl VtApp {
    pub(crate) fn pick(&mut self, ui: &mut Ui) {
        let Some(mut k) = self.picker.take() else { return };
        let analog = matches!(k.source, Source::Axis(_));
        let mut hit: Option<Target> = None;
        if k.capture && let Some(key) = capture_key(ui.ctx()) { hit = Some(Target::Key(key)); }
        let screen = ui.ctx().content_rect().size();
        let size = if analog { vec2(620.0, 330.0) } else { vec2((screen.x - 120.0).clamp(860.0, 1000.0), 440.0) };
        let title = format!("{}: {}", Self::source_name(&k.source), if k.edit.is_some() { "change target" } else { "new target" });
        let (cancel, close) = modal(ui, &self.tex, "picker", &title, size, |ui| {
            let mut cancel = false;
            ui.horizontal(|ui| {
                let w = ui.available_width();
                let r = field(ui, &mut k.search, "Search: space, trigger, wheel", (w - if analog { 88.0 } else { 296.0 }).max(180.0));
                if !k.capture && ui.memory(|m| m.focused().is_none()) { r.request_focus(); }
                if !analog && btn_w(ui, if k.capture { "Press any key now" } else { "Press a key to map it" }, if k.capture { Kind::Warn } else { Kind::Go }, 200.0).clicked() {
                    k.capture = !k.capture;
                    ui.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f); });
                }
                cancel = btn_w(ui, "Cancel", Kind::Plain, 80.0).clicked();
            });
            ui.add_space(4.0);
            let find = k.search.trim().to_lowercase();
            if !find.is_empty() {
                let list: Vec<_> = all_targets(analog).into_iter().filter(|(n, _)| find.split_whitespace().all(|w| n.to_lowercase().contains(w))).collect();
                if list.is_empty() { para(ui, "No target matches that.", DIM); }
                hit = hit.or(scroll(ui, "found", |ui| grid(ui, &list, if analog { 3 } else { 5 }, 38.0)));
                return cancel;
            }
            let own = |v: Vec<(&str, Target)>| v.into_iter().map(|(n, t)| (n.to_string(), t)).collect::<Vec<_>>();
            if analog {
                caption(ui, "Gamepad axis");
                hit = grid(ui, &own(pad_axes(true)), 3, 44.0);
                caption(ui, "Mouse");
                hit = hit.or(grid(ui, &own(mouse(true)), 3, 44.0));
                para(ui, "The axis drives these in proportion. For a key or button, cancel and add a digital zone.", DIM);
                return cancel;
            }
            seg(ui, &mut k.tab, &[(Tab::Pad, "Gamepad"), (Tab::Keys, "Keyboard"), (Tab::Mouse, "Mouse")], |_| false);
            ui.add_space(6.0);
            hit = hit.or(match k.tab {
                Tab::Keys => {
                    let a = ui.available_rect_before_wrap();
                    let u = (a.width() / 22.6).min(a.height() / 6.4);
                    let o = pos2(a.center().x - u * 11.3, a.top() + (a.height() - u * 6.3).max(0.0) * 0.3);
                    let mut hit = None;
                    for (key, x, y, w) in board() { if keycap(ui, Rect::from_min_size(o + vec2(x, y) * u, vec2(w * u, u)), cap(key), key.label()) { hit = Some(Target::Key(key)); } }
                    hit
                }
                Tab::Mouse => { caption(ui, "Buttons, wheel and movement"); grid(ui, &own(mouse(false)), 4, 52.0) }
                Tab::Pad => {
                    caption(ui, "Buttons");
                    let b: Vec<_> = PadButton::ALL.iter().map(|b| (b.label().to_string(), Target::PadButton(*b))).collect();
                    let x = grid(ui, &b, 8, 46.0);
                    ui.add_space(4.0);
                    caption(ui, "Sticks and triggers");
                    x.or(grid(ui, &own(pad_axes(false)), 5, 46.0))
                }
            });
            cancel
        });
        if let Some(t) = hit {
            let mut p = self.deck.work.clone();
            match k.edit { Some(i) => if let Some(b) = p.bindings.get_mut(i) { retarget(b, t); }, None => p.bindings.push(new_binding(k.source, t)) }
            self.apply(p);
        } else if !cancel && !close { self.picker = Some(k); }
    }
    fn source_name(s: &Source) -> String {
        match s {
            Source::Button(b) => Sel::Button(*b), Source::Axis(a) | Source::AxisZone { axis: a, .. } => Sel::Axis(*a), Source::Gear(g) => Sel::Gear(*g),
            Source::GearShift(d) => Sel::Shift(*d), Source::Tuner(n) => Sel::Tuner(*n), Source::TunerStep(d) => Sel::Dial(*d),
        }.title()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_drawn_keyboard_has_every_key_once() {
        let b = board();
        for k in Key::ALL { assert_eq!(b.iter().filter(|x| x.0 == *k).count(), 1, "{k:?}"); }
        for (i, p) in b.iter().enumerate() { for q in &b[i + 1..] {
            assert!(p.2 != q.2 || p.1 + p.3 <= q.1 + 0.01 || q.1 + q.3 <= p.1 + 0.01, "{:?} overlaps {:?}", p.0, q.0);
        } }
    }
}
